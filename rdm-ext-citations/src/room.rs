//! [`Room`]: how much a tour holds and shows (docs/tours.md#bounds).
//!
//! Source text is not trusted, and a small change can ask for a large tour:
//! each of 60,000 changed lines repeats the path of its file in a link. So
//! what a tour is made of is counted before it is kept, as what it comes to on
//! the page. What there is no room for loses its detail, not its name: every
//! changed file, changed section and broken citation is in the tour. Only the
//! lists that are [`Entry`]s end where their room does.

use std::borrow::Cow;

use crate::json::{CitationJson, CoversJson, PartlyParsedJson, SkippedJson};
use crate::tour_json::{CitingJson, List, UnlistedJson};

const MIB: usize = 1024 * 1024;

/// The most section and changed text one tour has, in bytes.
pub(crate) const TEXT: usize = 4 * MIB;

/// The most the places of the changed lines come to: the stops, the code that
/// cites them, and each run of lines with its link.
pub(crate) const PLACES: usize = 8 * MIB;

/// The most the detail of one list comes to: its entries that are more than a
/// name, its links on the page, and the line numbers of the files not
/// analysed.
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

/// What `covers` comes to beside its markup.
pub(crate) fn covers_size(covers: &CoversJson) -> usize {
    spelled(&covers.kind) + spelled(&covers.name)
}

/// What a broken citation comes to.
pub(crate) fn broken_size(citation: &CitationJson) -> usize {
    let names = [&citation.document, &citation.heading, &citation.text];
    MARKUP
        + 3 * spelled(&citation.path)
        + 2 * names.into_iter().map(|name| spelled(name)).sum::<usize>()
        + covers_size(&citation.covers)
}

/// What the code citing a section that changed without it comes to.
pub(crate) fn citing_size(citing: &CitingJson) -> usize {
    MARKUP + spelled(&citing.path) + covers_size(&citing.covers)
}

/// An entry of a list that ends where there is no more room for it.
pub(crate) trait Entry {
    /// The list.
    const LIST: List;

    /// What names it to a reader.
    fn name(&self) -> Cow<'_, str>;

    /// What it comes to.
    fn size(&self) -> usize;

    /// How many files it is.
    fn count(&self) -> u32 {
        1
    }
}

/// The first of `entries`, up to [`LIST`]. The others, all from one entry on,
/// are counted in `unlisted`.
pub(crate) fn listed<T: Entry>(
    entries: impl IntoIterator<Item = T>,
    unlisted: &mut Vec<UnlistedJson>,
) -> Vec<T> {
    let mut room = Room::new(LIST);
    let mut listed = Vec::new();
    let mut rest: Option<UnlistedJson> = None;
    for entry in entries {
        if rest.is_none() && room.take(entry.size()) {
            listed.push(entry);
            continue;
        }
        let name = shortened(&entry.name());
        let rest = rest.get_or_insert_with(|| UnlistedJson {
            list: T::LIST,
            count: 0,
            first: name.clone(),
            last: String::new(),
        });
        rest.count = rest.count.saturating_add(entry.count());
        rest.last = name;
    }
    unlisted.extend(rest);
    listed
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
    use crate::json::Reason;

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
        let mut unlisted = Vec::new();
        let half = "a".repeat(LIST / 2);
        let files = [&half, &half, "short", "other"].map(file);
        assert_eq!(listed(files, &mut unlisted).len(), 1);
        let rest = &unlisted[0];
        assert_eq!((rest.list, rest.count), (List::Undiffed, 3));
        assert_eq!(
            (rest.first.as_str(), rest.last.as_str()),
            (shortened(&half).as_str(), "other")
        );
        unlisted.clear();
        assert_eq!(listed([file("a")], &mut unlisted).len(), 1);
        assert_eq!(unlisted, []);
    }

    /// One entry of it is many files.
    #[test]
    fn the_files_not_searched_are_counted_beyond_the_end_of_their_list() {
        let group = |extension: Option<&str>, count| SkippedJson {
            reason: Reason::NoLanguage,
            extension: extension.map(str::to_string),
            count,
            paths: None,
        };
        // Written out it takes over half of the room.
        let long = "é".repeat(LIST / 20);
        let groups = [
            group(None, 2),
            group(Some(&long), 3),
            group(Some(&long), 5),
            group(Some("txt"), 7),
            group(None, 11),
        ];
        let mut unlisted = Vec::new();
        for (end, count, last) in [(5, 23, "no extension"), (4, 12, ".txt")] {
            let shown = listed(groups[..end].to_vec(), &mut unlisted);
            assert_eq!(shown, groups[..2]);
            let rest = UnlistedJson {
                list: List::Skipped,
                count,
                first: shortened(&long),
                last: last.to_string(),
            };
            assert_eq!(unlisted.pop(), Some(rest));
        }
        assert_eq!(listed(groups[..2].to_vec(), &mut unlisted), groups[..2]);
        assert_eq!(unlisted, []);
    }
}
