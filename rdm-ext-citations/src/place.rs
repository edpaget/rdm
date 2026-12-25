//! [`place`]: where in a tour each changed line of a file belongs.
//!
//! docs/specs/plan-data/tours.md#where-a-changed-line-goes decides it: the head
//! decides, and what is gone answers for itself. The first of these that
//! applies:
//!
//! 1. The line's side of the file cannot be analysed: it is only said to have
//!    changed, and why no more is known.
//! 2. The file is a document: the line belongs to its innermost section.
//! 3. An added line belongs to the innermost item around it with a citation
//!    that names a section, the file counting as the outermost item.
//! 4. A deleted line asks the items around it at the base in turn. One that
//!    the head still has hands over to rule 3, from there. One that is gone
//!    answers with its own citations.
//! 5. Nothing explains it.
//!
//! The last holds whatever is left, so no line can be lost.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::diff::{Changes, Side};
use crate::document::Document;
use crate::json::Reason;
use crate::outline::{Covered, Item, LineRange, Outline};

/// What is known of one side of a changed file.
#[derive(Debug, Clone, Copy)]
pub enum Analysis<'a> {
    /// The side has no such file, and so no line of it either.
    Absent,
    /// It cannot be analysed, for this reason.
    NotAnalysed(Reason),
    /// It is a document.
    Document(&'a Document),
    /// It is code: its outline, and what in it a citation that names a
    /// section covers.
    Code(&'a Outline, &'a HashSet<Covered>),
}

/// Where a changed line belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Home {
    /// Nowhere: its side of the file was not analysed, for this reason.
    NotAnalysed(Reason),
    /// This section of the document, on the line's own side.
    Section(usize),
    /// The citations that cover this, on that side.
    Cited(Side, Covered),
    /// Nothing explains it.
    Unexplained,
}

/// Consecutive changed lines of one side that belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// The side they are on.
    pub side: Side,
    /// The lines.
    pub lines: LineRange,
    /// Where they belong.
    pub home: Home,
    /// The innermost item around them on their own side, when nothing nearer
    /// than the file explains them. `None` too for lines nothing explains in a
    /// file only one side has.
    pub item: Option<usize>,
}

/// Code covered by a citation that names a section, with changed lines in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Covering {
    /// The side it is on.
    pub side: Side,
    /// What the citation covers.
    pub covers: Covered,
    /// How many changed lines in it have a nearer citation.
    pub narrower: u32,
}

/// Where the changed lines of one file belong.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Placement {
    /// Every changed line, once, in the order of the changes: those deleted
    /// in one place before those added there.
    pub runs: Vec<Run>,
    /// What explains any of them, by the nearest citation or not: the head's
    /// before the base's, each side's in file order.
    pub covering: Vec<Covering>,
}

/// Places every line `changes` deletes from `base` and adds in `head`.
///
/// # Examples
///
/// ```
/// use std::collections::HashSet;
/// use rdm_ext_citations::diff::{Changes, Side};
/// use rdm_ext_citations::language::Languages;
/// use rdm_ext_citations::outline::{Covered, Outline};
/// use rdm_ext_citations::place::{Analysis, Home, place};
///
/// let text = "// specs/a.md#x\nfn cited() {}\nfn other() {}\n";
/// let languages = Languages::shipped();
/// let rust = languages.for_path("a.rs").unwrap();
/// let outline = Outline::new(text, rust.parse(text).unwrap(), rust.separator());
/// let cited = HashSet::from([Covered::Item(0)]);
/// let head = Analysis::Code(&outline, &cited);
/// let runs = place(&Changes::addition(3), &Analysis::Absent, &head).runs;
/// let homes: Vec<_> = runs.iter().map(|run| (run.lines.end, run.home)).collect();
/// let explained = Home::Cited(Side::Head, Covered::Item(0));
/// assert_eq!(homes, [(2, explained), (3, Home::Unexplained)]);
/// ```
#[must_use]
pub fn place(changes: &Changes, base: &Analysis<'_>, head: &Analysis<'_>) -> Placement {
    let code = Code::new(changes, base, head);
    let owners = [
        (Side::Base, Owners::new(base)),
        (Side::Head, Owners::new(head)),
    ];
    // docs/specs/plan-data/tour-contents.md#added-and-deleted-files
    // An added or deleted file is one entry there, not one for each item: its
    // lines come without their items, so neighbouring ones are one run.
    let whole = [base, head]
        .iter()
        .any(|side| matches!(side, Analysis::Absent));
    // How many changed lines each node holds outside the ones within it.
    let mut held = vec![0; code.nodes.len()];
    let mut runs: Vec<Run> = Vec::new();
    for hunk in changes.hunks() {
        for (side, owners) in &owners {
            for line in hunk.on(*side).clone() {
                let at = usize::try_from(line).unwrap_or(usize::MAX);
                let (home, item) = match owners {
                    Owners::NotAnalysed(reason) => (Home::NotAnalysed(*reason), None),
                    Owners::Sections(sections) => match sections.get(at) {
                        Some(section) => (Home::Section(*section), None),
                        None => (Home::Unexplained, None),
                    },
                    Owners::Items(items) => {
                        let item = items.get(at).copied().flatten();
                        match code.node(*side, item) {
                            Some(node) => {
                                held[node] += 1;
                                code.home(node, item)
                            }
                            None => (Home::Unexplained, item),
                        }
                    }
                    Owners::None => (Home::Unexplained, None),
                };
                let item = item.filter(|_| !(whole && home == Home::Unexplained));
                let number = line.saturating_add(1);
                match runs.last_mut() {
                    Some(last)
                        if (last.side, last.home, last.item) == (*side, home, item)
                            && last.lines.end + 1 == number =>
                    {
                        last.lines.end = number;
                    }
                    _ => runs.push(Run {
                        side: *side,
                        lines: LineRange {
                            start: number,
                            end: number,
                        },
                        home,
                        item,
                    }),
                }
            }
        }
    }
    Placement {
        runs,
        covering: code.covering(held),
    }
}

/// What holds each line of one side.
enum Owners {
    None,
    NotAnalysed(Reason),
    Sections(Vec<usize>),
    Items(Vec<Option<usize>>),
}

impl Owners {
    fn new(analysis: &Analysis<'_>) -> Owners {
        match analysis {
            Analysis::Absent => Owners::None,
            Analysis::NotAnalysed(reason) => Owners::NotAnalysed(*reason),
            Analysis::Document(document) => Owners::Sections(document.sections_by_line()),
            Analysis::Code(outline, _) => Owners::Items(outline.owners()),
        }
    }
}

/// An item, or a file, as a changed line's citation is looked for in it.
struct Node {
    side: Side,
    covers: Covered,
    /// The node asked next. It comes before this one.
    around: Option<usize>,
    /// The first node with a citation, from this one outward.
    nearest: Option<usize>,
}

/// The nodes of one side's file and of its items.
struct Nodes {
    file: usize,
    items: Vec<usize>,
}

/// The items of both sides as one tree: those of the head, and those of the
/// base that the head no longer has, each beneath what the head still has of
/// what was around it.
struct Code {
    nodes: Vec<Node>,
    base: Option<Nodes>,
    head: Option<Nodes>,
}

impl Code {
    fn new(changes: &Changes, base: &Analysis<'_>, head: &Analysis<'_>) -> Code {
        let mut code = Code {
            nodes: Vec::new(),
            base: None,
            head: None,
        };
        if let Analysis::Code(outline, cited) = head {
            let file = code.push(Side::Head, Covered::File, None, cited);
            let kept = vec![None; outline.items().len()];
            let items = code.items(Side::Head, outline.items(), &kept, file, cited);
            code.head = Some(Nodes { file, items });
        }
        if let Analysis::Code(outline, cited) = base {
            let (file, kept) = match (&code.head, head) {
                (Some(nodes), Analysis::Code(head, _)) => {
                    let kept = counterparts(changes, outline.items(), head.items())
                        .into_iter()
                        .map(|item| item.map(|item| nodes.items[item]))
                        .collect();
                    (nodes.file, kept)
                }
                _ => (
                    code.push(Side::Base, Covered::File, None, cited),
                    vec![None; outline.items().len()],
                ),
            };
            let items = code.items(Side::Base, outline.items(), &kept, file, cited);
            code.base = Some(Nodes { file, items });
        }
        code
    }

    /// Adds a node, and returns its place.
    fn push(
        &mut self,
        side: Side,
        covers: Covered,
        around: Option<usize>,
        cited: &HashSet<Covered>,
    ) -> usize {
        let at = self.nodes.len();
        let nearest = if cited.contains(&covers) {
            Some(at)
        } else {
            around.and_then(|around| self.nodes[around].nearest)
        };
        self.nodes.push(Node {
            side,
            covers,
            around,
            nearest,
        });
        at
    }

    /// The nodes of `items`: the ones in `kept`, and a new one for each of the
    /// others.
    fn items(
        &mut self,
        side: Side,
        items: &[Item],
        kept: &[Option<usize>],
        file: usize,
        cited: &HashSet<Covered>,
    ) -> Vec<usize> {
        let mut nodes = Vec::with_capacity(items.len());
        for (at, item) in items.iter().enumerate() {
            nodes.push(kept[at].unwrap_or_else(|| {
                let around = item.parent.map_or(file, |parent| nodes[parent]);
                self.push(side, Covered::Item(at), Some(around), cited)
            }));
        }
        nodes
    }

    fn node(&self, side: Side, item: Option<usize>) -> Option<usize> {
        let nodes = match side {
            Side::Base => self.base.as_ref()?,
            Side::Head => self.head.as_ref()?,
        };
        Some(item.map_or(nodes.file, |item| nodes.items[item]))
    }

    /// Where the lines of `node` belong, and `item` when that is to be named
    /// with them.
    fn home(&self, node: usize, item: Option<usize>) -> (Home, Option<usize>) {
        let Some(nearest) = self.nodes[node].nearest else {
            return (Home::Unexplained, item);
        };
        let Node { side, covers, .. } = self.nodes[nearest];
        (
            Home::Cited(side, covers),
            item.filter(|_| covers == Covered::File),
        )
    }

    /// The nodes with a citation that explain a changed line, given how many
    /// each node holds itself.
    fn covering(&self, held: Vec<u32>) -> Vec<Covering> {
        let mut explained = vec![0; self.nodes.len()];
        for (node, held) in self.nodes.iter().zip(&held) {
            if let Some(nearest) = node.nearest {
                explained[nearest] += held;
            }
        }
        let mut within = held;
        for (at, node) in self.nodes.iter().enumerate().rev() {
            if let Some(around) = node.around {
                within[around] += within[at];
            }
        }
        self.nodes
            .iter()
            .enumerate()
            .filter(|(at, node)| node.nearest == Some(*at) && within[*at] > 0)
            .map(|(at, node)| Covering {
                side: node.side,
                covers: node.covers,
                narrower: within[at] - explained[at],
            })
            .collect()
    }
}

/// How many items of one name are compared with one of the other side. Source
/// text is not trusted: without a bound, a line that holds thousands of small
/// functions of one name has each compared with each. More than this many
/// around the same lines do not occur in real code.
// docs/specs/plan-data/tour-bounds.md#limits
// Of the items of one name the first in the file are the ones compared.
const COMPARED: usize = 64;

/// The items of the head with one kind and name.
struct Namesakes {
    /// How many there are.
    count: usize,
    /// The first of them.
    first: usize,
    /// Those that hold an unchanged line, in file order.
    holding: Vec<Holding>,
    /// For each of `holding`, the end of the last of the lines of those up to
    /// it: one can be inside the one before it.
    reach: Vec<u32>,
}

/// An item with the unchanged lines it holds.
struct Holding {
    item: usize,
    lines: Unchanged,
}

/// The unchanged lines of an item, as ranges of all those of the file: the
/// same numbers are the same lines on both sides.
struct Unchanged {
    all: Range<u32>,
    /// Those of its code, after the comments and attributes above it.
    code: Range<u32>,
}

/// How many numbers are in both ranges.
fn shared(a: &Range<u32>, b: &Range<u32>) -> u32 {
    a.end.min(b.end).saturating_sub(a.start.max(b.start))
}

/// For each item of `base`, the one of `head` it still is.
///
/// A kind and name that is there once on both sides is the same item, whatever
/// changed in it. Otherwise it is the item of that name that holds the most
/// unchanged lines of its code, then the most of all its lines, then the first
/// in the file. One that holds no unchanged line of it is another item.
// docs/specs/plan-data/tours.md#where-a-changed-line-goes
// This decides which item is "the same on both sides". Code comes before
// comments: a comment that stays above a new item can be longer than the body
// that moved down.
fn counterparts(changes: &Changes, base: &[Item], head: &[Item]) -> Vec<Option<usize>> {
    fn key(item: &Item) -> (&str, &str) {
        (&item.kind, &item.name)
    }
    let unchanged = |side, item: &Item| {
        let before = |line| changes.unchanged_before(side, line);
        let end = before(item.lines.end);
        Unchanged {
            all: before(item.lines.start - 1)..end,
            code: before(item.code - 1)..end,
        }
    };
    let mut once: HashMap<(&str, &str), bool> = HashMap::new();
    for item in base {
        once.entry(key(item))
            .and_modify(|once| *once = false)
            .or_insert(true);
    }
    let mut named: HashMap<(&str, &str), Namesakes> = HashMap::new();
    for (at, item) in head.iter().enumerate() {
        if !once.contains_key(&key(item)) {
            continue;
        }
        let namesakes = named.entry(key(item)).or_insert_with(|| Namesakes {
            count: 0,
            first: at,
            holding: Vec::new(),
            reach: Vec::new(),
        });
        namesakes.count += 1;
        let lines = unchanged(Side::Head, item);
        if !lines.all.is_empty() {
            let last = namesakes.reach.last().copied().unwrap_or(0);
            namesakes.reach.push(lines.all.end.max(last));
            namesakes.holding.push(Holding { item: at, lines });
        }
    }
    base.iter()
        .map(|item| {
            let namesakes = named.get(&key(item))?;
            if namesakes.count == 1 && once[&key(item)] {
                return Some(namesakes.first);
            }
            let Unchanged { all, code } = unchanged(Side::Base, item);
            let from = namesakes.reach.partition_point(|&reach| reach <= all.start);
            namesakes.holding[from..]
                .iter()
                .take_while(|found| found.lines.all.start < all.end)
                .take(COMPARED)
                .map(|found| {
                    let of_code = shared(&found.lines.code, &code);
                    (found.item, (of_code, shared(&found.lines.all, &all)))
                })
                .filter(|(_, (_, lines))| *lines > 0)
                // The first of equals, where `max_by_key` has the last.
                .min_by_key(|(_, most)| Reverse(*most))
                .map(|(item, _)| item)
        })
        .collect()
}
