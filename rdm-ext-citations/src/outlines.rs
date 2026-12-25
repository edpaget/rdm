//! [`Outlines`]: the documents of both revisions a tour looks up, as far as
//! there is room for their headings.
//!
//! [`Sections`](crate::lookup::Sections) is the same lookup for one revision,
//! without a limit: every document it is asked for is read and kept. `rdm
//! citation` uses it, and it gives way to this one when `rdm citation list`
//! gets a limit too.

use std::collections::HashMap;
use std::rc::Rc;

use rdm_kernel::source::SourceRepo;

use crate::diff::Side;
use crate::document::Document;
use crate::error::Result;
use crate::json::Reason;
use crate::room::{OUTLINES, Room};
use crate::scan::{LARGEST, Scan};

/// What is known of a document on one side. One that was left out is there,
/// and nobody read what it has: a citation of it is not broken, and no section
/// of it is unchanged.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Known<'d> {
    /// The revision has no such document.
    Missing,
    /// It has, and it was not read, for this reason.
    LeftOut(Reason),
    Held(&'d Document),
}

impl<'d> Known<'d> {
    /// The document, when it was read.
    pub(crate) fn held(self) -> Option<&'d Document> {
        match self {
            Known::Held(document) => Some(document),
            Known::Missing | Known::LeftOut(_) => None,
        }
    }
}

/// One side of a document looked up.
enum Kept {
    Missing,
    LeftOut(Reason),
    /// Both sides share it when they are the same.
    Held(Rc<Document>),
}

/// A document looked up.
struct Looked {
    path: Rc<str>,
    base: Kept,
    head: Kept,
}

/// Parses documents as long as there is room for their headings.
struct Parsing {
    /// What is left for the headings.
    room: Room,
    /// A document took more than there was room for, so what is judged of one
    /// before it is parsed cannot be relied on.
    ended: bool,
}

impl Parsing {
    fn new(bytes: usize) -> Parsing {
        Parsing {
            room: Room::new(bytes),
            ended: false,
        }
    }

    /// The document whose base and head `sides` are, where it has them; `None`
    /// when there is no room for its headings. `most` says from the bytes of a
    /// side the most its [`size`](Document::size) can be.
    // docs/specs/plan-data/tour-bounds.md#headings
    // This is decided before the document is parsed, as the memory
    // that takes may stay with the process, and is several times what is kept.
    // Should `most` be too low all the same, that one document is dropped, and
    // no other is parsed.
    fn parse(
        &mut self,
        sides: [Option<&[u8]>; 2],
        most: fn(&[u8]) -> usize,
    ) -> Option<[Option<Rc<Document>>; 2]> {
        let [base, head] = sides;
        let same = base == head;
        let most = |side: Option<&[u8]>| side.map_or(0, most);
        let both = most(head) + if same { 0 } else { most(base) };
        if self.ended || !self.room.has(both) {
            return None;
        }
        let mut parse = |content: &[u8]| {
            let document = Document::new(&String::from_utf8_lossy(content));
            self.ended = !self.room.take(document.size());
            (!self.ended).then(|| Rc::new(document))
        };
        let head = match head {
            Some(content) => Some(parse(content)?),
            None => None,
        };
        let base = match base {
            Some(_) if same => head.clone(),
            Some(content) => Some(parse(content)?),
            None => None,
        };
        Some([base, head])
    }
}

/// The documents looked up so far.
pub(crate) struct Outlines<'s, 'a, S> {
    base: &'s Scan<'a, S>,
    head: &'s Scan<'a, S>,
    parsing: Parsing,
    looked: HashMap<&'s str, Looked>,
    /// How many there was no room for.
    pub(crate) left_out: u32,
}

impl<'s, 'a, S: SourceRepo> Outlines<'s, 'a, S> {
    pub(crate) fn new(base: &'s Scan<'a, S>, head: &'s Scan<'a, S>) -> Outlines<'s, 'a, S> {
        Outlines {
            base,
            head,
            parsing: Parsing::new(OUTLINES),
            looked: HashMap::new(),
            left_out: 0,
        }
    }

    /// The document at `path` on `side`. The first time both sides are looked
    /// up.
    pub(crate) fn of(&mut self, side: Side, path: &str) -> Result<Known<'_>> {
        if !self.looked.contains_key(path) {
            self.look_up(path)?;
        }
        Ok(self.known(side, path))
    }

    /// The document at `path` on `side`, one looked up before. One that is on
    /// neither side is not remembered, as source text can cite any number of
    /// them, and is [missing](Known::Missing) as well.
    pub(crate) fn known(&self, side: Side, path: &str) -> Known<'_> {
        let Some(looked) = self.looked.get(path) else {
            return Known::Missing;
        };
        let kept = match side {
            Side::Base => &looked.base,
            Side::Head => &looked.head,
        };
        match kept {
            Kept::Missing => Known::Missing,
            Kept::LeftOut(reason) => Known::LeftOut(*reason),
            Kept::Held(document) => Known::Held(document),
        }
    }

    /// `path`, shared by all that name the document there.
    pub(crate) fn path(&self, path: &str) -> Rc<str> {
        match self.looked.get(path) {
            Some(looked) => Rc::clone(&looked.path),
            None => path.into(),
        }
    }

    fn look_up(&mut self, path: &str) -> Result<()> {
        let scans = [self.base, self.head];
        let Some(name) = scans.iter().find_map(|scan| scan.document_name(path)) else {
            return Ok(());
        };
        let base = self.base.document_content(path)?;
        let head = self.head.document_content(path)?;
        // docs/specs/plan-data/tour-bounds.md#documents-that-are-not-read
        // What became of a section takes both sides, so both are read or
        // neither.
        let too_large = |content: &Option<Vec<u8>>| {
            content
                .as_ref()
                .is_some_and(|content| content.len() > LARGEST)
        };
        let parsed = if too_large(&base) || too_large(&head) {
            Err(Reason::TooLarge)
        } else {
            let sides = [base.as_deref(), head.as_deref()];
            let parsed = self.parsing.parse(sides, Document::size_at_most);
            self.left_out += u32::from(parsed.is_none());
            parsed.ok_or(Reason::TooManyHeadings)
        };
        let [base, head] = match parsed {
            Ok(sides) => sides.map(|side| side.map_or(Kept::Missing, Kept::Held)),
            Err(reason) => [base, head].map(|side| match side {
                Some(_) => Kept::LeftOut(reason),
                None => Kept::Missing,
            }),
        };
        let path = path.into();
        self.looked.insert(name, Looked { path, base, head });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LARGE: &[u8] = b"# a\n# b\n# c\n";

    /// Room for one heading, and not for three.
    fn small() -> Parsing {
        Parsing::new(Document::size_at_most(b"# a\n"))
    }

    #[test]
    fn a_document_without_room_is_left_out_and_a_smaller_one_is_not() {
        let mut parsing = small();
        let of = Document::size_at_most;
        assert!(parsing.parse([None, Some(LARGE)], of).is_none());
        let [base, head] = parsing.parse([Some(b"# a\n"), None], of).unwrap();
        assert_eq!((base.unwrap().headings().len(), head), (1, None));
    }

    /// No document is known whose bytes say too little.
    #[test]
    fn after_a_document_larger_than_its_bytes_say_none_is_parsed() {
        for sides in [[None, Some(LARGE)], [Some(LARGE), Some(b"# a\n")]] {
            let mut parsing = small();
            assert!(parsing.parse(sides, |_| 0).is_none());
            for next in [&b"# a\n"[..], b"a\n"] {
                assert!(parsing.parse([None, Some(next)], |_| 0).is_none());
            }
        }
    }
}
