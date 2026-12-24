//! Which files two revisions differ in, and how.
//!
//! docs/specs/plan-data/tours.md#which-changes-it-shows names every kind of
//! change. The files of both revisions are listed and compared by path, kind
//! and object id, so only what changed is read.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rdm_kernel::source::{ListedKind, SourceRepo};

use crate::diff::cost;
use crate::error::Result;
use crate::scan::{Listed, Scan};
use crate::tour_json::{WholeChange, WholeFileJson};

/// A file with changed lines.
pub(crate) struct ChangedFile<'s> {
    pub(crate) path: &'s str,
    /// Whether `path` is its name and that of no other. Else it is text to
    /// count, not to analyse: nothing can name it.
    pub(crate) named: bool,
    pub(crate) symlink: bool,
    /// What the base has of it.
    pub(crate) base: Option<&'s Listed>,
    /// What the head has of it.
    pub(crate) head: Option<&'s Listed>,
    /// What finding its changed lines costs.
    pub(crate) cost: u64,
}

/// A file that changed as a whole. It borrows what names it: a change may move
/// any number of files, and not all of them are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WholeFile<'s> {
    pub(crate) path: &'s str,
    pub(crate) change: WholeChange,
    /// Where a moved file was.
    pub(crate) from: Option<&'s str>,
    /// The object it was at the base.
    base: Option<&'s str>,
    /// The object it is at the head.
    head: Option<&'s str>,
}

impl WholeFile<'_> {
    pub(crate) fn json(self) -> WholeFileJson {
        WholeFileJson {
            path: self.path.to_string(),
            change: self.change,
            from: self.from.map(str::to_string),
            base: self.base.map(str::to_string),
            head: self.head.map(str::to_string),
        }
    }
}

/// The files with changed lines and those that changed as a whole, each by
/// path. A path whose file became something else is two changes.
pub(crate) fn changed_files<'s, S: SourceRepo>(
    base: &'s Scan<'_, S>,
    head: &'s Scan<'_, S>,
) -> Result<(Vec<ChangedFile<'s>>, Vec<WholeFile<'s>>)> {
    let paths: BTreeSet<&String> = base.files().keys().chain(head.files().keys()).collect();
    let mut pairs: Vec<Pair<'_>> = Vec::new();
    for path in paths {
        let at = |files: &'s BTreeMap<String, Listed>| {
            let file = files.get(path).into_iter();
            file.flat_map(Listed::all).collect::<Vec<_>>()
        };
        let (mut was, mut is) = (at(base.files()), at(head.files()));
        // What both sides have did not change.
        was.retain(|was| {
            let same = |is: &&Listed| was.id.is_some() && (was.kind, &was.id) == (is.kind, &is.id);
            let same = is.iter().position(same);
            same.map(|same| is.remove(same)).is_none()
        });
        match (&was[..], &is[..]) {
            ([was], [is]) if was.kind == is.kind => pairs.push(Pair {
                path,
                was: Some(was),
                is: Some(is),
            }),
            // Nothing says which of several became which.
            _ => {
                let gone = was.into_iter().map(|was| (Some(was), None));
                let came = is.into_iter().map(|is| (None, Some(is)));
                let both = gone.chain(came);
                pairs.extend(both.map(|(was, is)| Pair { path, was, is }));
            }
        }
    }

    let moved = moved(base, &pairs)?;
    let mut whole: Vec<WholeFile<'_>> = moved
        .iter()
        .map(|&(from, to)| {
            let Pair { path, was, .. } = pairs[from];
            WholeFile {
                from: Some(path),
                base: was.and_then(|file| file.id.as_deref()),
                ..pairs[to].whole(WholeChange::Moved)
            }
        })
        .collect();
    let moved: HashSet<usize> = moved
        .into_iter()
        .flat_map(|(from, to)| [from, to])
        .collect();
    let mut files = Vec::new();
    for (at, pair) in pairs.iter().enumerate() {
        if moved.contains(&at) {
            continue;
        }
        let Pair { path, was, is } = *pair;
        let known = [was, is].iter().flatten().all(|file| file.id.is_some());
        let kind = was.or(is).map(|file| file.kind);
        if kind == Some(ListedKind::Gitlink) {
            // Another repository's commit: there is nothing to compare.
            whole.push(pair.whole(if known {
                WholeChange::Submodule
            } else {
                WholeChange::Unknown
            }));
            continue;
        }
        let read = |scan: &Scan<'_, S>, file: Option<&Listed>| {
            file.map(|file| scan.content_of(path, file)).transpose()
        };
        let (old, new) = (read(base, was)?, read(head, is)?);
        if matches!(old, Some(None)) || matches!(new, Some(None)) {
            whole.push(pair.whole(WholeChange::Unknown));
            continue;
        }
        let (old, new) = (old.flatten(), new.flatten());
        let named = [&old, &new].into_iter().flatten().all(|file| file.named);
        let (old, new) = (old.map(|file| file.bytes), new.map(|file| file.bytes));
        let sides = || [&old, &new].into_iter().flatten();
        // Without IDs every file comes here, changed or not.
        if old == new {
            continue;
        }
        if sides().any(|content| content.contains(&0)) {
            whole.push(pair.whole(WholeChange::Binary));
        } else if sides().all(Vec::is_empty) {
            whole.push(pair.whole(WholeChange::Empty));
        } else {
            files.push(ChangedFile {
                path,
                named,
                symlink: kind == Some(ListedKind::Symlink),
                base: was,
                head: is,
                cost: match (&old, &new) {
                    (Some(old), Some(new)) => cost(old, new),
                    _ => 0,
                },
            });
        }
    }
    whole.sort_by_key(|file| file.path);
    // Of several files at one path, those there is the same to say of.
    whole.dedup();
    Ok((files, whole))
}

/// One path, with what is there on both sides, or on one.
struct Pair<'a> {
    path: &'a String,
    was: Option<&'a Listed>,
    is: Option<&'a Listed>,
}

impl<'a> Pair<'a> {
    /// Its file, as one that changed as a whole.
    fn whole(&self, change: WholeChange) -> WholeFile<'a> {
        WholeFile {
            path: self.path,
            change,
            from: None,
            base: self.was.and_then(|file| file.id.as_deref()),
            head: self.is.and_then(|file| file.id.as_deref()),
        }
    }
}

/// The files that only moved, each as the places in `pairs` of its removal and
/// its addition: the content of the one removed is that of the one added, and
/// of no other of either, and there is some.
fn moved<S: SourceRepo>(base: &Scan<'_, S>, pairs: &[Pair<'_>]) -> Result<Vec<(usize, usize)>> {
    /// The pairs with one content; `None` when there are several.
    type ByContent<'a> = HashMap<(bool, &'a str), Option<usize>>;
    let mut removed = ByContent::new();
    let mut added = ByContent::new();
    for (at, Pair { was, is, .. }) in pairs.iter().enumerate() {
        let (file, found) = match (was, is) {
            (Some(was), None) => (was, &mut removed),
            (None, Some(is)) => (is, &mut added),
            _ => continue,
        };
        if let Some(id) = file
            .id
            .as_deref()
            .filter(|_| file.kind != ListedKind::Gitlink)
        {
            found
                .entry((file.kind == ListedKind::Symlink, id))
                .and_modify(|at| *at = None)
                .or_insert(Some(at));
        }
    }
    let mut moved = Vec::new();
    for (content, from) in removed {
        let (Some(from), Some(Some(to))) = (from, added.get(&content)) else {
            continue;
        };
        let Pair { path, was, .. } = pairs[from];
        let content = was.map(|file| base.content_of(path, file)).transpose()?;
        if content
            .flatten()
            .is_some_and(|content| !content.bytes.is_empty())
        {
            moved.push((from, *to));
        }
    }
    moved.sort_unstable();
    Ok(moved)
}
