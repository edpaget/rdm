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

/// The documents looked up so far.
pub(crate) struct Outlines<'s, 'a, S> {
    base: &'s Scan<'a, S>,
    head: &'s Scan<'a, S>,
    /// What is left for their headings.
    room: Room,
    looked: HashMap<&'s str, Looked>,
    /// How many there was no room for.
    pub(crate) left_out: u32,
}

impl<'s, 'a, S: SourceRepo> Outlines<'s, 'a, S> {
    pub(crate) fn new(base: &'s Scan<'a, S>, head: &'s Scan<'a, S>) -> Outlines<'s, 'a, S> {
        Outlines {
            base,
            head,
            room: Room::new(OUTLINES),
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
        // docs/tours.md#bounds
        // "Headings" and "Reading": what became of a section takes both sides,
        // so both are read or neither. That is decided from their bytes: the
        // memory it takes to parse a document may stay with the process, and
        // is several times what is kept of it.
        let same = base == head;
        let too_large = |content: &Option<Vec<u8>>| {
            content
                .as_ref()
                .is_some_and(|content| content.len() > LARGEST)
        };
        let most = |content: &Option<Vec<u8>>| content.as_deref().map_or(0, Document::size_at_most);
        let left_out = if too_large(&base) || too_large(&head) {
            Some(Reason::TooLarge)
        } else if !self
            .room
            .has(most(&head) + if same { 0 } else { most(&base) })
        {
            self.left_out += 1;
            Some(Reason::TooManyHeadings)
        } else {
            None
        };
        let mut keep = |content: Option<Vec<u8>>| match (content, left_out) {
            (None, _) => Kept::Missing,
            (Some(_), Some(reason)) => Kept::LeftOut(reason),
            (Some(content), None) => {
                let document = Document::new(&String::from_utf8_lossy(&content));
                // Never more than the bound there was room for.
                self.room.take(document.size());
                Kept::Held(Rc::new(document))
            }
        };
        let head = keep(head);
        let base = match (&head, same) {
            (Kept::Held(document), true) => Kept::Held(Rc::clone(document)),
            _ => keep(base),
        };
        let path = path.into();
        self.looked.insert(name, Looked { path, base, head });
        Ok(())
    }
}
