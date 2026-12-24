//! [`Room`]: how much a tour holds and shows (docs/tours.md#bounds).
//!
//! Source text is not trusted, and a small change can ask for a large tour:
//! each of 60,000 changed lines repeats the path of its file in a link. So
//! what a tour is made of is counted before it is kept, as what it comes to on
//! the page.

use std::borrow::Cow;

use crate::json::{CoversJson, PartlyParsedJson, SkippedJson};
use crate::tour_json::{
    BrokenJson, CitingJson, List, NotAnalysedJson, UnlistedJson, WholeFileJson,
};

const MIB: usize = 1024 * 1024;

/// The most section and changed text one tour has, in bytes.
pub(crate) const TEXT: usize = 4 * MIB;

/// The most the places of the changed lines come to: the stops, the code that
/// cites them, and each run of lines with its link.
pub(crate) const PLACES: usize = 8 * MIB;

/// The most one list of files or citations comes to, and the line numbers of
/// the files not analysed.
pub(crate) const LIST: usize = MIB;

/// What an entry, a heading or a link comes to beside the names in it.
pub(crate) const MARKUP: usize = 300;

/// What a run of lines comes to when only its numbers are kept.
pub(crate) const NUMBERS: usize = 100;

/// What a line shown comes to beside its text.
pub(crate) const NUMBER: usize = 10;

/// How many characters of a name that is cut are kept, the last ones.
const NAME_LENGTH: usize = 200;

/// `name`, or its last [`NAME_LENGTH`] characters after an ellipsis.
pub(crate) fn shortened(name: &str) -> String {
    match name.char_indices().rev().nth(NAME_LENGTH - 1) {
        Some((start, _)) if start > 0 => format!("…{}", &name[start..]),
        _ => name.to_string(),
    }
}

/// The most bytes `name` takes once: a control character is written out, as
/// `\u{1b}`, and a link has most characters but letters and digits encoded.
pub(crate) fn spelled(name: &str) -> usize {
    let plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"-_./".contains(byte);
    let bytes = name.as_bytes().iter();
    bytes.map(|byte| if plain(byte) { 1 } else { 6 }).sum()
}

/// What is left of a limit, in bytes.
pub(crate) struct Room(usize);

impl Room {
    pub(crate) fn new(bytes: usize) -> Room {
        Room(bytes)
    }

    /// Takes `bytes` when there are as many, and says whether there were.
    pub(crate) fn take(&mut self, bytes: usize) -> bool {
        let left = self.0.checked_sub(bytes);
        self.0 = left.unwrap_or(self.0);
        left.is_some()
    }
}

/// An entry of one of the lists there may be no room for.
pub(crate) trait Entry {
    /// The list.
    const LIST: List;

    /// What names it to a reader.
    fn name(&self) -> Cow<'_, str>;

    /// What it comes to.
    fn size(&self) -> usize;

    /// How many files or citations it is.
    fn count(&self) -> u32 {
        1
    }

    /// How many changed lines it stands for.
    fn lines(&self) -> u32 {
        0
    }
}

/// The first entries of a list, up to [`LIST`], and how many more there are.
pub(crate) struct Listed<T> {
    entries: Vec<T>,
    room: Room,
    rest: Option<UnlistedJson>,
}

impl<T: Entry> Listed<T> {
    pub(crate) fn new() -> Listed<T> {
        Listed {
            entries: Vec::new(),
            room: Room::new(LIST),
            rest: None,
        }
    }

    /// Adds `entry`, or counts it when there is no room for it or was none for
    /// an earlier one: what is left out is all from one entry on.
    pub(crate) fn push(&mut self, entry: T) {
        if self.rest.is_none() && self.room.take(entry.size()) {
            self.entries.push(entry);
            return;
        }
        let name = shortened(&entry.name());
        let rest = self.rest.get_or_insert_with(|| UnlistedJson {
            list: T::LIST,
            count: 0,
            lines: 0,
            first: name.clone(),
            last: String::new(),
        });
        rest.count = rest.count.saturating_add(entry.count());
        rest.lines = rest.lines.saturating_add(entry.lines());
        rest.last = name;
    }

    /// The entries; what they leave out is added to `unlisted`.
    pub(crate) fn into_entries(self, unlisted: &mut Vec<UnlistedJson>) -> Vec<T> {
        unlisted.extend(self.rest);
        self.entries
    }
}

impl<T: Entry> Extend<T> for Listed<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, entries: I) {
        entries.into_iter().for_each(|entry| self.push(entry));
    }
}

/// What `covers` comes to beside its markup.
pub(crate) fn covers_size(covers: &CoversJson) -> usize {
    spelled(&covers.kind) + spelled(&covers.name)
}

impl Entry for NotAnalysedJson {
    const LIST: List = List::NotAnalysed;

    fn name(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.path)
    }

    /// Its line numbers have a limit of their own.
    fn size(&self) -> usize {
        MARKUP + 3 * spelled(&self.path)
    }

    fn lines(&self) -> u32 {
        self.lines
    }
}

impl Entry for WholeFileJson {
    const LIST: List = List::WholeFiles;

    fn name(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.path)
    }

    fn size(&self) -> usize {
        MARKUP + 3 * spelled(&self.path) + 2 * self.from.as_deref().map_or(0, spelled)
    }
}

impl Entry for BrokenJson {
    const LIST: List = List::Broken;

    fn name(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.citation.path)
    }

    fn size(&self) -> usize {
        let citation = &self.citation;
        let names = [&citation.document, &citation.heading, &citation.text];
        MARKUP
            + 3 * spelled(&citation.path)
            + 2 * names.into_iter().map(|name| spelled(name)).sum::<usize>()
            + covers_size(&citation.covers)
    }
}

/// A citation of a section that changed without its code, the one at `section`
/// of those.
pub(crate) struct Citing {
    pub(crate) section: usize,
    pub(crate) citation: CitingJson,
}

impl Entry for Citing {
    const LIST: List = List::Citing;

    fn name(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.citation.path)
    }

    fn size(&self) -> usize {
        MARKUP + spelled(&self.citation.path) + covers_size(&self.citation.covers)
    }
}

impl Entry for PartlyParsedJson {
    const LIST: List = List::PartlyParsed;

    fn name(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.path)
    }

    fn size(&self) -> usize {
        MARKUP + spelled(&self.path)
    }
}

impl Entry for SkippedJson {
    const LIST: List = List::Skipped;

    fn name(&self) -> Cow<'_, str> {
        match &self.extension {
            Some(extension) => Cow::Owned(format!(".{extension}")),
            None => Cow::Borrowed("no extension"),
        }
    }

    fn size(&self) -> usize {
        MARKUP + self.extension.as_deref().map_or(0, spelled)
    }

    fn count(&self) -> u32 {
        u32::try_from(self.count).unwrap_or(u32::MAX)
    }
}

/// A file whose lines were not compared one by one.
pub(crate) struct Undiffed(pub(crate) String);

impl Entry for Undiffed {
    const LIST: List = List::Undiffed;

    fn name(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.0)
    }

    fn size(&self) -> usize {
        MARKUP + spelled(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_keeps_its_end() {
        assert_eq!(shortened("Landing::refuse"), "Landing::refuse");
        let whole = "é".repeat(NAME_LENGTH);
        assert_eq!(shortened(&whole), whole);
        let long = format!("{whole}::refuse");
        let short = shortened(&long);
        assert!(short.starts_with('…') && short.ends_with("::refuse"));
        assert_eq!(short.chars().count(), NAME_LENGTH + 1);
    }

    #[test]
    fn a_list_is_cut_after_the_last_entry_with_room_and_counts_the_rest() {
        let file = |path: &str| Undiffed(path.to_string());
        let mut listed = Listed::new();
        let half = "a".repeat(LIST / 2);
        listed.extend([&half, &half, "short", "other"].map(file));
        let mut unlisted = Vec::new();
        assert_eq!(listed.into_entries(&mut unlisted).len(), 1);
        let rest = &unlisted[0];
        assert_eq!((rest.list, rest.count), (List::Undiffed, 3));
        assert_eq!(
            (rest.first.as_str(), rest.last.as_str()),
            (shortened(&half).as_str(), "other")
        );
        let mut listed = Listed::new();
        listed.extend([file("a")]);
        unlisted.clear();
        assert_eq!(listed.into_entries(&mut unlisted).len(), 1);
        assert_eq!(unlisted, []);
    }
}
