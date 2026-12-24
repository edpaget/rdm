//! [`place`]: where in a tour each changed line of a file belongs.
//!
//! docs/tours.md#where-a-changed-line-goes decides it: the head decides, and
//! what is gone answers for itself. The first of these that applies:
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

use std::collections::{HashMap, HashSet};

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
    /// than the file explains them.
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

/// The items of one side with one kind and name, in file order.
#[derive(Default)]
struct Namesakes {
    items: Vec<usize>,
    /// For each of them, how many unchanged lines of the file come before the
    /// end of the last of those up to it.
    reach: Vec<u32>,
}

/// For each item of `base`, the one of `head` it still is: the one of the same
/// kind and name when there is one on both sides, else the first of that name
/// that holds an unchanged line of it.
fn counterparts(changes: &Changes, base: &[Item], head: &[Item]) -> Vec<Option<usize>> {
    fn key(item: &Item) -> (&str, &str) {
        (&item.kind, &item.name)
    }
    // Where the lines of an item are among the unchanged ones.
    let unchanged = |side, item: &Item| {
        let before = |line| changes.unchanged_before(side, line);
        (before(item.lines.start - 1), before(item.lines.end))
    };
    let mut once: HashMap<(&str, &str), bool> = HashMap::new();
    for item in base {
        once.entry(key(item))
            .and_modify(|once| *once = false)
            .or_insert(true);
    }
    let mut named: HashMap<(&str, &str), Namesakes> = HashMap::new();
    for (at, item) in head.iter().enumerate() {
        if once.contains_key(&key(item)) {
            let namesakes = named.entry(key(item)).or_default();
            let (_, end) = unchanged(Side::Head, item);
            let reach = namesakes.reach.last().map_or(end, |last| end.max(*last));
            namesakes.items.push(at);
            namesakes.reach.push(reach);
        }
    }
    base.iter()
        .map(|item| {
            let Namesakes { items, reach } = named.get(&key(item))?;
            if items.len() == 1 && once[&key(item)] {
                return items.first().copied();
            }
            let (start, end) = unchanged(Side::Base, item);
            if start == end {
                return None;
            }
            let found = *items.get(reach.partition_point(|&reach| reach <= start))?;
            let (first, _) = unchanged(Side::Head, &head[found]);
            (first < end).then_some(found)
        })
        .collect()
}
