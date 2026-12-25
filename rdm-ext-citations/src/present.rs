//! What the text and the page of a tour both make of its JSON: text that is
//! safe to show, lines with their numbers, and the changes of one item
//! together. The text of the lookups ([`crate::display`]) takes what is safe
//! to show, and how a section and cited code are named, from here too.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;

use crate::diff::Side;
use crate::json::{Broken, CitationJson, CoversJson, SkippedJson};
use crate::outline::LineRange;
use crate::tour_json::{
    AtHead, BrokenJson, LinkedFromJson, List, MoreBrokenJson, NotExplainedJson, OmittedJson,
    RunJson, SectionRefJson, Status, StopJson, TourJson, UncodedJson, UnexplainedItemJson,
    UnexplainedJson, WholeChange, WholeFileJson,
};

/// `text` with every control character but tab written out, and those that
/// change the direction of the text around them. Source text is not trusted:
/// it could steer a terminal, or show a line as another one.
// docs/guidance/threat-model.md#trust-3--source-text-from-a-projects-outside-contributors-is-not-trusted
// This alone decides what of such text is safe to show: every string from the
// source repository passes it on its way to a reader. The JSON of an
// operation keeps the text as it is.
pub(crate) fn visible(text: &str) -> Cow<'_, str> {
    let hidden = |c: char| {
        (c.is_control() && c != '\t')
            || matches!(
                c,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
    };
    if !text.contains(hidden) {
        return Cow::Borrowed(text);
    }
    let mut shown = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        if hidden(c) {
            let _ = write!(shown, "{}", c.escape_default());
        } else {
            shown.push(c);
        }
    }
    Cow::Owned(shown)
}

/// `text` in one line, its white space as single spaces, and [`visible`].
pub(crate) fn one_line(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    visible(&words.join(" ")).into_owned()
}

/// What a citation says of its section, in one line.
pub(crate) fn said(text: &str) -> String {
    let words = one_line(text);
    if words.is_empty() {
        return "cited without a word of its own".to_string();
    }
    words
}

/// `text` without its line feeds at the end, each line [`visible`].
pub(crate) fn visible_lines(text: &str) -> String {
    let lines: Vec<Cow<'_, str>> = text.trim_end().split('\n').map(visible).collect();
    lines.join("\n")
}

/// The lines of `run` with their numbers; `None` when they are not shown.
pub(crate) fn numbered(run: &RunJson) -> Option<impl Iterator<Item = (u32, Cow<'_, str>)>> {
    let text = run.text.as_deref()?;
    let lines = text
        .split_inclusive('\n')
        .map(|line| visible(line.strip_suffix('\n').unwrap_or(line)));
    Some((run.start..).zip(lines))
}

/// `<document>#<heading>`, or where in the document the text without one is.
pub(crate) fn section(document: &str, heading: Option<&str>) -> String {
    match heading {
        Some(heading) => format!("{}#{}", visible(document), visible(heading)),
        None => format!("{} above its first heading", visible(document)),
    }
}

/// [`section`] for a named section.
pub(crate) fn section_ref(section: &SectionRefJson) -> String {
    self::section(&section.document, section.heading.as_deref())
}

/// `<kind> <name> (<first>-<last line>)`; for a file, `the whole file`.
pub(crate) fn covers(covers: &CoversJson) -> String {
    if covers.kind == "file" {
        return "the whole file".to_string();
    }
    format!(
        "{} {} ({}-{})",
        covers.kind,
        visible(&covers.name),
        covers.lines.start,
        covers.lines.end
    )
}

/// What follows the name of cited code that the head may not have.
pub(crate) fn at_head(at_head: AtHead) -> &'static str {
    match at_head {
        AtHead::There => "",
        AtHead::Gone => ", gone at the head",
        AtHead::Unknown => ", as the base has it (the head was not fully analysed)",
    }
}

/// What stands above changed lines that only a citation of their whole file
/// explains.
const BY_FILE: &str = "Covered only by a citation of the whole file:";

/// What stands above the changed lines of the cited code `covers`.
pub(crate) fn above_changes(covers: &CoversJson) -> &'static str {
    if covers.kind == "file" {
        BY_FILE
    } else {
        "Its changed lines:"
    }
}

/// `<path>: <item>` for changed code no citation covers; `between items` for
/// what is in none.
pub(crate) fn unexplained(path: &str, found: &ItemChanges<'_>) -> String {
    let item = match found.item {
        None => "between items".to_string(),
        // docs/tours.md#what-it-cannot-explain
        // Only an added or deleted file is an entry as a whole. Where fewer
        // lines follow than it has, a citation explains the others.
        Some(CoversJson { kind, lines, .. }) if kind == "file" => {
            let LineRange { start, end } = *lines;
            let file = match found.side {
                Side::Head => "a new file",
                Side::Base => "a deleted file",
            };
            let all = count(found.runs.iter().copied()) == end - start + 1;
            let rest = if all {
                ""
            } else {
                ", but for what a citation explains"
            };
            format!("{file} ({start}-{end}){rest}")
        }
        Some(item) => covers(item),
    };
    format!("{}: {item}", visible(path))
}

/// The names of the sections beneath `stop`; empty when there are none.
pub(crate) fn subsections(stop: &StopJson) -> String {
    let names: Vec<String> = stop
        .subsections
        .iter()
        .map(|beneath| format!("#{}", visible(&beneath.heading)))
        .collect();
    names.join(", ")
}

/// `<document>`, or `<document> (part <n>)`: what links a section.
pub(crate) fn linking(from: &LinkedFromJson) -> String {
    let document = visible(&from.document);
    match from.part {
        Some(part) => format!("{document} (part {part})"),
        None => document.into_owned(),
    }
}

/// What stands for the changed lines of a section when there is no room for
/// them.
pub(crate) const TEXT_CHANGES_LEFT_OUT: &str =
    "Too much changed to show which lines: its document is among the files not analysed.";

pub(crate) fn status(status: Status) -> &'static str {
    match status {
        Status::Unchanged => "text unchanged",
        Status::Unknown => "text not compared",
        Status::Changed => "text changed",
        Status::Added => "added",
        Status::Removed => "removed",
    }
}

/// Code of a tour a reader can be led to.
pub(crate) struct Source<'t> {
    pub(crate) path: &'t str,
    pub(crate) side: Side,
    /// The lines; `None` for the file.
    pub(crate) lines: Option<LineRange>,
}

/// One entry of a list: `label`, which names `source`, then `rest`.
pub(crate) struct Item<'t> {
    pub(crate) source: Option<Source<'t>>,
    pub(crate) label: String,
    pub(crate) rest: String,
}

/// The lists of what a tour cannot explain, but for the changed code: each
/// with its title, and there when it is empty too.
pub(crate) fn lists(not_explained: &NotExplainedJson) -> [(&'static str, Vec<Item<'_>>); 7] {
    let NotExplainedJson {
        code: _,
        not_analysed,
        whole_files,
        broken,
        more_broken,
        sections,
        more_sections,
        file_citations,
        partly_parsed,
        skipped,
    } = not_explained;
    let file = |path: &str, rest| Item {
        source: None,
        label: visible(path).into_owned(),
        rest,
    };
    [
        (
            "Changed files not analysed",
            not_analysed
                .iter()
                .map(|found| Item {
                    source: found.changes.first().map(|run| Source {
                        path: &found.path,
                        side: run.side,
                        lines: Some(LineRange {
                            start: run.start,
                            end: run.end,
                        }),
                    }),
                    ..file(&found.path, {
                        let lines = counted(found.lines, "changed line");
                        let places = match &found.changes[..] {
                            [] => String::new(),
                            changes => format!(", {}", places(changes)),
                        };
                        format!(": {}: {lines}{places}", found.reason)
                    })
                })
                .collect(),
        ),
        (
            "Files changed as a whole",
            whole_files
                .iter()
                .map(|found| {
                    let side = match (&found.head, &found.base) {
                        (Some(_), _) => Some(Side::Head),
                        (None, Some(_)) => Some(Side::Base),
                        (None, None) => None,
                    };
                    Item {
                        source: side.filter(|_| found.change != WholeChange::Submodule).map(
                            |side| Source {
                                path: &found.path,
                                side,
                                lines: None,
                            },
                        ),
                        ..file(&found.path, format!(": {}", whole_file(found)))
                    }
                })
                .collect(),
        ),
        (
            "Citations that name no section",
            broken
                .iter()
                .map(broken_citation)
                .chain(more_broken.iter().map(|found| {
                    let MoreBrokenJson { path, lines } = found;
                    let numbers: Vec<String> = lines.iter().map(u32::to_string).collect();
                    let lines = if lines.len() == 1 { "line" } else { "lines" };
                    file(
                        path,
                        format!(
                            ": too many to show what each cites: {lines} {}",
                            numbers.join(", ")
                        ),
                    )
                }))
                .collect(),
        ),
        ("Sections changed without the code citing them", {
            let uncited =
                |found: &&UncodedJson| found.citations.is_empty() && found.more_citations == 0;
            let cited = sections.iter().filter(|found| !uncited(found));
            let cited = cited.map(|found| {
                let citing: Vec<String> = found
                    .citations
                    .iter()
                    .map(|citing| {
                        let path = visible(&citing.path);
                        format!("{path}:{} {}", citing.line, covers(&citing.covers))
                    })
                    .collect();
                let shown = match &citing[..] {
                    [] => None,
                    citing => Some(format!("at {}", citing.join(", "))),
                };
                let more = match found.more_citations {
                    0 => None,
                    more => Some(format!(
                        "in {} there is no room to show",
                        counted(more, "place")
                    )),
                };
                let places: Vec<String> = shown.into_iter().chain(more).collect();
                let name = section(&found.document, found.heading.as_deref());
                file(&name, format!(": cited {}", places.join(", and ")))
            });
            let names = |headings: &mut dyn Iterator<Item = Option<&str>>| {
                let names: Vec<String> = headings
                    .map(|heading| match heading {
                        Some(heading) => format!("#{}", visible(heading)),
                        None => "the text above its first heading".to_string(),
                    })
                    .collect();
                names.join(", ")
            };
            let uncited: Vec<_> = sections.iter().filter(uncited).collect();
            let uncited = uncited.chunk_by(|a, b| a.document == b.document);
            let uncited = uncited.map(|found| {
                let names = names(&mut found.iter().map(|found| found.heading.as_deref()));
                file(
                    &found[0].document,
                    format!(": no citation found of {names}"),
                )
            });
            let more = more_sections.iter().map(|found| {
                let names = names(&mut found.headings.iter().map(Option::as_deref));
                file(
                    &found.document,
                    format!(": too many to show what cites each: {names}"),
                )
            });
            cited.chain(uncited).chain(more).collect()
        }),
        (
            "Covered only by a citation of the whole file",
            file_citations
                .iter()
                .map(|found| {
                    let sections: Vec<String> = found.sections.iter().map(section_ref).collect();
                    let lines = counted(found.lines, "changed line");
                    file(
                        &found.path,
                        format!(": {lines}, by {}", sections.join(", ")),
                    )
                })
                .collect(),
        ),
        (
            "Files read in part",
            partly_parsed
                .iter()
                .map(|found| {
                    let rest = format!(
                        ": its line {} is not understood, so what is there may be missing or \
                         misplaced",
                        found.line
                    );
                    file(&found.path, rest)
                })
                .collect(),
        ),
        ("Files not searched for citations", {
            let reasons = skipped.chunk_by(|a, b| a.reason == b.reason);
            reasons
                .map(|found| {
                    let groups: Vec<String> = found.iter().map(group).collect();
                    file(
                        &found[0].reason.to_string(),
                        format!(": {}", groups.join(", ")),
                    )
                })
                .collect()
        }),
    ]
}

/// `count` of the things named `one`.
fn counted(count: u32, one: &str) -> String {
    let more = if count == 1 { "" } else { "s" };
    format!("{count} {one}{more}")
}

/// How many places [`places`] names.
const PLACES: usize = 10;

/// Where `runs` are, `-<first>-<last>` or `+<first>-<last>` each, the first
/// [`PLACES`] of them.
pub(crate) fn places<'r>(runs: impl IntoIterator<Item = &'r RunJson>) -> String {
    let mut runs = runs.into_iter();
    let mut named: Vec<String> = runs.by_ref().take(PLACES).map(place).collect();
    let (more, lines) = runs.fold((0u32, 0), |(more, lines), run| {
        (more + 1, lines + count([run]))
    });
    if more > 0 {
        named.push(format!("and {lines} lines in {more} more places"));
    }
    named.join(", ")
}

/// `-<first>-<last>` or `+<first>-<last>`, or its one line.
pub(crate) fn place(run: &RunJson) -> String {
    let RunJson { start, end, .. } = run;
    let sign = sign(run.side);
    if start == end {
        format!("{sign}{start}")
    } else {
        format!("{sign}{start}-{end}")
    }
}

/// What a line of `side` is marked with.
pub(crate) fn sign(side: Side) -> char {
    match side {
        Side::Base => '-',
        Side::Head => '+',
    }
}

/// What stands above each of `runs` to say which item it is in: `None` above one
/// that is where the run before it is, and above all when none names an item,
/// as in code that is one item itself.
pub(crate) fn item_lines(runs: &[&RunJson]) -> Vec<Option<String>> {
    let named = runs.iter().any(|run| run.item.is_some());
    let mut before = None;
    runs.iter()
        .map(|run| {
            // A run without its text does not say whether it is in one.
            let at = (
                run.item.as_deref(),
                run.item.is_none() && run.text.is_none(),
            );
            let new = named && before.replace(at) != Some(at);
            new.then(|| match at {
                (Some(item), _) => format!("in {}:", visible(item)),
                (None, true) => "item not shown:".to_string(),
                (None, false) => "between items:".to_string(),
            })
        })
        .collect()
}

/// `runs` without those of nothing but blank lines, and those.
pub(crate) fn without_blank<'r>(
    runs: impl IntoIterator<Item = &'r RunJson>,
) -> (Vec<&'r RunJson>, Vec<&'r RunJson>) {
    let blank = |run: &RunJson| {
        run.text
            .as_deref()
            .is_some_and(|text| text.trim().is_empty())
    };
    runs.into_iter()
        .partition(|run| run.no_newline || !blank(run))
}

fn whole_file(file: &WholeFileJson) -> String {
    let change = match file.change {
        WholeChange::Moved => "moved, unchanged",
        WholeChange::Binary => "not text",
        WholeChange::Submodule => "a submodule",
        WholeChange::Empty => "an empty file",
        WholeChange::Unknown => "cannot be compared",
    };
    if let Some(from) = &file.from {
        return format!("{change}, from {}", visible(from));
    }
    match (&file.base, &file.head) {
        (Some(base), Some(head)) => format!("{change}, from {base} to {head}"),
        (Some(base), None) => format!("{change}, removed at {base}"),
        (None, Some(head)) => format!("{change}, added at {head}"),
        (None, None) => change.to_string(),
    }
}

fn broken_citation(found: &BrokenJson) -> Item<'_> {
    let CitationJson {
        path,
        line,
        document,
        heading,
        broken,
        ..
    } = &found.citation;
    let missing = match broken {
        Some(Broken::DocumentMissing) => "no such document",
        _ => "no such heading",
    };
    let by = if found.by_this_range {
        ", which this change removed"
    } else {
        ""
    };
    Item {
        source: Some(Source {
            path,
            side: Side::Head,
            lines: Some(LineRange {
                start: *line,
                end: *line,
            }),
        }),
        label: format!("{}:{line}", visible(path)),
        rest: format!(
            " cites {}: {missing}{by}",
            section(document, Some(heading.as_str()))
        ),
    }
}

/// `skipped` as a number of files: "970 `.snap` files".
pub(crate) fn group(skipped: &SkippedJson) -> String {
    let files = if skipped.count == 1 { "file" } else { "files" };
    match &skipped.extension {
        Some(extension) => format!("{} `.{}` {files}", skipped.count, visible(extension)),
        None => format!("{} {files} without an extension", skipped.count),
    }
}

/// How many lines `runs` are.
pub(crate) fn count<'r>(runs: impl IntoIterator<Item = &'r RunJson>) -> u32 {
    runs.into_iter().map(|run| run.end - run.start + 1).sum()
}

/// How much of the change is where.
pub(crate) fn summary(tour: &TourJson) -> String {
    let left = &tour.not_explained;
    let text = count(tour.stops.iter().flat_map(text_changes));
    let code = tour.stops.iter().flat_map(|stop| &stop.code);
    let explained = count(code.flat_map(|code| &code.changes));
    let items = left.code.iter().flat_map(|file| &file.items);
    let unexplained = count(items.flat_map(|item| &item.changes));
    let not_analysed: u32 = left.not_analysed.iter().map(|file| file.lines).sum();
    if text + explained + unexplained + not_analysed == 0 && left.whole_files.is_empty() {
        return "No content changed.".to_string();
    }
    let mut said = format!(
        "Sections with a change: {}. Changed lines: {text} of the documents, {explained} of code \
         a citation explains, {unexplained} of code none explains, {not_analysed} not analysed.",
        tour.stops.len()
    );
    // None of these is in the numbers of lines.
    let unknown = |file: &&WholeFileJson| file.change == WholeChange::Unknown;
    let unknown = left.whole_files.iter().filter(unknown).count();
    let whole = left.whole_files.len() - unknown;
    if whole > 0 {
        let _ = write!(said, " Files changed as a whole: {whole}.");
    }
    if unknown > 0 {
        let _ = write!(
            said,
            " Files that cannot be compared, so their changed lines are not counted: {unknown}."
        );
    }
    said
}

/// What the bounds left out: a code and a sentence each; none when that is
/// nothing.
pub(crate) fn omitted(omitted: &OmittedJson) -> Vec<(&'static str, String)> {
    let OmittedJson {
        files,
        lines,
        sections,
        undiffed,
        unlisted,
    } = omitted;
    let mut said = Vec::new();
    if *files > 0 {
        said.push(format!(
            "Too many changes to show where each one belongs: {} listed as not analysed.",
            match files {
                1 => "1 file is".to_string(),
                files => format!("{files} files are"),
            }
        ));
    }
    if *lines > 0 || *sections > 0 {
        said.push(format!(
            "Too much changed to show whole: {lines} changed lines and {sections} sections are \
             named without their text."
        ));
    }
    for rest in unlisted {
        let what = match rest.list {
            List::PartlyParsed => "files read in part",
            List::Skipped => "files not searched for citations",
            List::Undiffed => "files not compared line by line",
        };
        said.push(format!(
            "Too many {what} to list them all: {} more, from {} to {}.",
            rest.count,
            visible(&rest.first),
            visible(&rest.last)
        ));
    }
    let mut said: Vec<_> = said
        .into_iter()
        .map(|said| ("output-limit", said))
        .collect();
    if !undiffed.is_empty() {
        let names: Vec<_> = undiffed.iter().map(|path| visible(path)).collect();
        said.push((
            "diff-budget",
            format!(
                "Too much changed to compare line by line, so lines that did not change are shown \
                 as changed: {}.",
                names.join(", ")
            ),
        ));
    }
    said
}

/// The changed lines of the text of `stop` there is room for.
pub(crate) fn text_changes(stop: &StopJson) -> &[RunJson] {
    stop.text_changes.as_deref().unwrap_or_default()
}

/// What happened to the text of `stop` when that is all there is to say of its
/// changed lines: they are the text shown.
pub(crate) fn whole_text(stop: &StopJson) -> Option<String> {
    let done = match stop.status {
        Status::Added => "added",
        Status::Removed => "removed",
        Status::Unchanged | Status::Unknown | Status::Changed => return None,
    };
    // More than one run when a subsection is between its lines, or some of
    // them did not change.
    let [run] = text_changes(stop) else {
        return None;
    };
    let LineRange { start, end } = stop.lines;
    let whole = stop.text.is_some() && (run.start, run.end) == (start, end);
    whole.then(|| format!("Lines {start}-{end}, all {done}."))
}

/// The changed lines of one item no citation explains, of both sides, or those
/// of an added or deleted file.
pub(crate) struct ItemChanges<'t> {
    /// The item, as the head has it when it does, or the file; `None` between
    /// items.
    pub(crate) item: Option<&'t CoversJson>,
    /// The side that has the item so.
    pub(crate) side: Side,
    /// Those deleted in one place before those added there.
    pub(crate) runs: Vec<&'t RunJson>,
}

/// The changed lines of each file, to tell which deleted and added ones are in
/// one place.
pub(crate) struct Changed<'t> {
    /// By file and side: the start of each run, and how many changed lines
    /// come before it.
    before: HashMap<(&'t str, Side), Vec<(u32, u32)>>,
}

impl<'t> Changed<'t> {
    pub(crate) fn new(tour: &'t TourJson) -> Changed<'t> {
        let stops = tour.stops.iter().flat_map(|stop| {
            let text = (stop.document.as_str(), text_changes(stop));
            let code = stop.code.iter();
            std::iter::once(text).chain(code.map(|code| (code.path.as_str(), &code.changes[..])))
        });
        let code = tour.not_explained.code.iter().flat_map(|file| {
            let items = file.items.iter();
            items.map(|item| (file.path.as_str(), &item.changes[..]))
        });
        let mut before: HashMap<(&str, Side), Vec<(u32, u32)>> = HashMap::new();
        for (path, runs) in stops.chain(code) {
            for run in runs {
                let of = before.entry((path, run.side)).or_default();
                of.push((run.start, run.end - run.start + 1));
            }
        }
        for runs in before.values_mut() {
            runs.sort_unstable();
            let mut total = 0;
            for (_, lines) in runs {
                total += std::mem::replace(lines, total);
            }
        }
        Changed { before }
    }

    /// How many unchanged lines of the file at `path` come before `run`: the
    /// same for the deleted and the added lines of one place.
    fn unchanged_before(&self, path: &str, run: &RunJson) -> u32 {
        let changed = self.before.get(&(path, run.side)).and_then(|runs| {
            let at = runs.binary_search_by_key(&run.start, |(start, _)| *start);
            at.ok().map(|at| runs[at].1)
        });
        run.start.saturating_sub(changed.unwrap_or(0))
    }

    /// The changes of `file` by item: those of one that has its name to itself
    /// on each side together, as one item.
    pub(crate) fn items(&self, file: &'t UnexplainedJson) -> Vec<ItemChanges<'t>> {
        let name = |item: &'t UnexplainedItemJson| {
            let item = item.item.as_ref();
            item.map(|item| (item.kind.as_str(), item.name.as_str()))
        };
        let mut named: HashMap<_, Vec<&UnexplainedItemJson>> = HashMap::new();
        for item in &file.items {
            named.entry(name(item)).or_default().push(item);
        }
        let mut found = Vec::with_capacity(file.items.len());
        for item in &file.items {
            let (runs, item) = match named[&name(item)][..] {
                [first, second] if first.side != second.side => {
                    if std::ptr::eq(item, second) {
                        continue;
                    }
                    let mut runs: Vec<&RunJson> =
                        first.changes.iter().chain(&second.changes).collect();
                    runs.sort_by_key(|run| {
                        let before = self.unchanged_before(&file.path, run);
                        (before, run.side, run.start)
                    });
                    let of_head = if first.side == Side::Head {
                        first
                    } else {
                        second
                    };
                    (runs, of_head)
                }
                _ => (item.changes.iter().collect(), item),
            };
            found.push(ItemChanges {
                side: item.side,
                item: item.item.as_ref(),
                runs,
            });
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_would_steer_a_terminal_or_turn_a_line_is_written_out() {
        assert_eq!(visible("a\tb é"), "a\tb é");
        assert_eq!(visible("\u{1b}[2J\r"), "\\u{1b}[2J\\r");
        assert_eq!(visible("x\u{202e}y\u{9b}"), "x\\u{202e}y\\u{9b}");
        assert_eq!(visible_lines("a\r\nb\n\n"), "a\\r\nb");
        for (control, shown) in [
            ('\u{061c}', "\\u{61c}"),
            ('\u{200e}', "\\u{200e}"),
            ('\u{200f}', "\\u{200f}"),
            ('\u{202a}', "\\u{202a}"),
            ('\u{202b}', "\\u{202b}"),
            ('\u{202c}', "\\u{202c}"),
            ('\u{202d}', "\\u{202d}"),
            ('\u{202e}', "\\u{202e}"),
            ('\u{2066}', "\\u{2066}"),
            ('\u{2067}', "\\u{2067}"),
            ('\u{2068}', "\\u{2068}"),
            ('\u{2069}', "\\u{2069}"),
        ] {
            assert_eq!(visible(&control.to_string()), shown);
        }
    }

    #[test]
    fn a_run_is_numbered_from_its_first_line() {
        let run = |text: Option<&str>| RunJson {
            side: Side::Head,
            start: 7,
            end: 8,
            item: None,
            text: text.map(str::to_string),
            no_newline: false,
        };
        let read = run(Some("a\n\n"));
        let lines: Vec<(u32, String)> = numbered(&read)
            .unwrap()
            .map(|(number, line)| (number, line.into_owned()))
            .collect();
        assert_eq!(lines, [(7, "a".to_string()), (8, String::new())]);
        assert!(numbered(&run(None)).is_none());
    }
}
