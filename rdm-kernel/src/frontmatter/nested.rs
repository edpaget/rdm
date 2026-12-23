//! Keys a type does not declare inside one of its own values: finding them
//! when a document is read, and putting them back when it is written.
//!
//! A typed view writes its values from its model, so what it does not
//! declare inside them is not in what it writes. The view therefore declares
//! which of its values hold mappings, and how each mapping is recognised
//! again after a change ([`Nested`]). Nothing here knows any kind.

use std::collections::{HashMap, HashSet};

use super::tree::{Map, Node, NodeValue, Tree, resolved};
use super::{
    Entry, Replacement, Rewritten, adjusted, content_end, entries_of_serialized, first_on_its_line,
    foreign_alias_error, outdented, source_of,
};
use crate::error::FrontmatterError;

/// A mapping a frontmatter type holds in one of its values: the value of a
/// key, or each item of the list there.
///
/// # Examples
///
/// ```
/// use rdm_kernel::frontmatter::{Nested, NestedKeys, Same, UnknownKeys, read_entries};
/// use rdm_kernel::doc::Doc;
///
/// // `notes` is a list of `{id, text}`, each told from the others by `id`.
/// const NESTED: &[Nested] = &[Nested {
///     key: "notes",
///     keys: NestedKeys::Struct(|| &["id", "text"]),
///     same: Same::Keys(&["id"]),
///     nested: &[],
/// }];
///
/// let text = "notes:\n- id: 1\n  text: old\n  color: 1.10\n";
/// let read = read_entries(text).unwrap().unwrap();
/// let unknown = UnknownKeys::read(text, &read, &["notes"], NESTED).unwrap();
///
/// let written = read_entries("notes:\n- id: 1\n  text: new\n").unwrap().unwrap();
/// let doc = Doc::from_view(written, &unknown, String::new()).unwrap();
/// assert_eq!(
///     doc.entry("notes"),
///     Some("notes:\n- id: 1\n  text: new\n  color: 1.10")
/// );
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Nested {
    /// The key holding the mapping, or the list of mappings.
    pub key: &'static str,
    /// The keys the type declares in the mapping.
    pub keys: NestedKeys,
    /// How the mapping is recognised after the document changed.
    pub same: Same,
    /// The mappings inside it.
    pub nested: &'static [Nested],
}

/// The keys a type declares in a [`Nested`] mapping. Every other key in it
/// is kept as it was read.
#[derive(Debug, Clone, Copy)]
pub enum NestedKeys {
    /// Those of one struct, as [`struct_fields`](super::struct_fields) lists
    /// them.
    Struct(fn() -> &'static [&'static str]),
    /// Those of the variant the value of `tag` names.
    Tagged {
        /// The key naming the variant, declared by every one of them.
        tag: &'static str,
        /// Each variant's name and its own keys. A mapping whose tag names
        /// none of them declares nothing but the tag.
        variants: &'static [(&'static str, &'static [&'static str])],
    },
}

/// What makes a [`Nested`] mapping the same one after a change.
///
/// Mappings under one key that are equal by this are paired in the order
/// they are written.
#[derive(Debug, Clone, Copy)]
pub enum Same {
    /// The values of these keys, those the mapping declares. A key that is
    /// absent equals one that is null.
    Keys(&'static [&'static str]),
    /// Its position in the list.
    Position,
}

/// One key inside a declared value that the type does not declare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NestedUnknown {
    /// The mapping it was read from.
    address: Vec<Step>,
    /// The entry, as it reads at column 0.
    entry: Entry,
}

/// One level of a nested mapping's address.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    key: &'static str,
    identity: Identity,
    /// How many mappings with this identity stand before it under `key`.
    nth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Identity {
    Keys(Vec<Option<String>>),
    Position(usize),
}

impl NestedKeys {
    /// Whether the type declares `key` in `map`.
    fn declares(self, map: &Map, anchors: &Anchors<'_>, key: &str) -> bool {
        match self {
            NestedKeys::Struct(keys) => keys().contains(&key),
            NestedKeys::Tagged { tag, variants } => {
                key == tag
                    || variants
                        .iter()
                        .find(|(name, _)| value_of(map, anchors, tag).as_deref() == Some(*name))
                        .is_some_and(|(_, keys)| keys.contains(&key))
            }
        }
    }
}

/// The anchored nodes of a text, by the anchor's id.
type Anchors<'t> = HashMap<usize, &'t Node>;

/// The scalar text of `map`'s first entry under `key`, or `None` when there
/// is none, it reads as null or it is no scalar.
fn value_of(map: &Map, anchors: &Anchors<'_>, key: &str) -> Option<String> {
    let (_, value) = map
        .entries
        .iter()
        .find(|(name, _)| name.scalar() == Some(key))?;
    resolved(value, anchors).scalar().map(str::to_string)
}

/// A declared nested mapping found in a text.
struct NestedMapping<'t> {
    address: Vec<Step>,
    keys: NestedKeys,
    map: &'t Map,
    node: &'t Node,
}

/// Every mapping of `tree` that `nested` declares, each after the mappings
/// inside it.
fn nested_mappings<'t>(
    tree: &'t Tree,
    anchors: &Anchors<'t>,
    nested: &[Nested],
) -> Vec<NestedMapping<'t>> {
    let mut found = Vec::new();
    if let Some(top) = tree.top() {
        find(top, nested, anchors, &mut Vec::new(), &mut found);
    }
    found
}

fn find<'t>(
    map: &'t Map,
    nested: &[Nested],
    anchors: &Anchors<'t>,
    address: &mut Vec<Step>,
    found: &mut Vec<NestedMapping<'t>>,
) {
    for (key, value) in &map.entries {
        let Some(declared) = nested
            .iter()
            .find(|nested| key.scalar() == Some(nested.key))
        else {
            continue;
        };
        let value = resolved(value, anchors);
        let items = match &value.value {
            NodeValue::List(items) => items.iter().map(|item| resolved(item, anchors)).collect(),
            _ => vec![value],
        };
        let mut seen: Vec<Identity> = Vec::new();
        for (position, node) in items.into_iter().enumerate() {
            let NodeValue::Map(item) = &node.value else {
                continue;
            };
            let identity = match declared.same {
                Same::Position => Identity::Position(position),
                Same::Keys(keys) => Identity::Keys(
                    keys.iter()
                        .map(|key| {
                            declared
                                .keys
                                .declares(item, anchors, key)
                                .then(|| value_of(item, anchors, key))
                                .flatten()
                        })
                        .collect(),
                ),
            };
            let nth = seen.iter().filter(|seen| **seen == identity).count();
            seen.push(identity.clone());
            address.push(Step {
                key: declared.key,
                identity,
                nth,
            });
            find(item, declared.nested, anchors, address, found);
            found.push(NestedMapping {
                address: address.clone(),
                keys: declared.keys,
                map: item,
                node,
            });
            address.pop();
        }
    }
}

/// How a mapping's key is told from another: its text as the reader decodes
/// it, or as written when it is a collection or reads as null.
fn key_name(text: &Rewritten<'_>, key: &Node) -> String {
    match key.scalar() {
        Some(name) => name.to_string(),
        None => source_of(text, key.start, key.end),
    }
}

/// Every key of `text` that a mapping `nested` declares holds and does not
/// itself declare, with where it was found.
pub(super) fn undeclared_in(
    text: &Rewritten<'_>,
    nested: &[Nested],
) -> Result<Vec<NestedUnknown>, FrontmatterError> {
    let tree = Tree::read(text)?;
    let anchors = tree.anchors();
    let mut unknown = Vec::new();
    for mapping in nested_mappings(&tree, &anchors, nested) {
        for (position, (key, value)) in mapping.map.entries.iter().enumerate() {
            let name = key_name(text, key);
            if mapping.keys.declares(mapping.map, &anchors, &name) {
                continue;
            }
            let source = if mapping.map.block {
                block_entry(text, mapping.node, position, key, value)
            } else {
                flow_entry(text, key, value)
            };
            unknown.push(NestedUnknown {
                address: mapping.address.clone(),
                entry: entry(text, name, source, mapping.map.block, key, value),
            });
        }
    }
    Ok(unknown)
}

/// The text of the entry at `position` of `mapping`, a block mapping, as it
/// reads at column 0.
fn block_entry(
    text: &Rewritten<'_>,
    mapping: &Node,
    position: usize,
    key: &Node,
    value: &Node,
) -> String {
    let adjusted = text.as_str();
    // The first entry may share its line with the dash of the list item the
    // mapping is; every other one starts its own.
    let start = if position == 0 {
        mapping.start
    } else {
        first_on_its_line(adjusted, key.start)
    };
    outdented(
        &source_of(text, start, value.end.max(key.end)),
        column_at(adjusted, mapping.start),
    )
}

/// The text of an entry of a flow mapping, as an entry of a block mapping
/// at column 0 has it: every line after the first indented past the key.
/// An anchor or a tag on the key itself is not kept.
fn flow_entry(text: &Rewritten<'_>, key: &Node, value: &Node) -> String {
    let name = source_of(text, key.start, key.end);
    let rest = source_of(text, key.end, value.end.max(key.end));
    let rest = rest.trim_start();
    let value = rest.strip_prefix(':').unwrap_or(rest).trim();
    let entry = if value.is_empty() {
        format!("{name}:")
    } else {
        format!("{name}: {value}")
    };
    // Where a line of a flow value or a quoted scalar starts carries no
    // meaning.
    let mut lines = entry.split('\n');
    let mut laid_out = lines.next().unwrap_or_default().to_string();
    for line in lines {
        laid_out.push('\n');
        let line = line.trim_start_matches([' ', '\t']);
        if !line.is_empty() {
            laid_out.push_str("  ");
            laid_out.push_str(line);
        }
    }
    laid_out
}

/// The entry `key`: `value` with `source` as its text, and the anchors and
/// aliases in it.
fn entry(
    text: &Rewritten<'_>,
    name: String,
    source: String,
    block: bool,
    key: &Node,
    value: &Node,
) -> Entry {
    let mut anchors = Vec::new();
    let mut aliases = Vec::new();
    let mut note = |node: &Node| {
        if node.anchor != 0 {
            anchors.push(node.anchor);
        }
        if let NodeValue::Alias(id) = node.value {
            aliases.push((id, source_of(text, node.start, node.end)));
        }
    };
    key.visit(&mut |node| {
        if block || node.anchor == 0 {
            note(node);
        }
    });
    value.visit(&mut note);
    Entry {
        key: name,
        empty_line_when_last: source.ends_with('\n'),
        text: source,
        foreign_alias: None,
        anchors,
        aliases,
    }
}

/// The column the byte offset `at` of `text` is in, counted from 0. What
/// precedes it on its line is indentation and the dashes of list items.
fn column_at(text: &str, at: usize) -> usize {
    at - text[..at].rfind(['\n', '\r']).map_or(0, |at| at + 1)
}

/// `written`, the entries a type wrote, with each of `unknown` put back into
/// the mapping it was read from, found by `declared`; `others` are the
/// top-level entries that will follow them.
pub(super) fn placed(
    unknown: &[NestedUnknown],
    declared: &[Nested],
    written: &[Entry],
    others: &[Entry],
) -> Result<Vec<Entry>, FrontmatterError> {
    let mut text = String::new();
    for entry in written {
        push_line(&mut text, &entry.text);
    }
    let source = adjusted(&text);
    let tree = Tree::read(&source)?;
    let mut changes: Vec<Change> = Vec::new();
    // The anchors on the nested keys already written.
    let mut defined: HashSet<usize> = HashSet::new();
    for mapping in nested_mappings(&tree, &tree.anchors(), declared) {
        let kept: Vec<&Entry> = unknown
            .iter()
            .filter(|unknown| unknown.address == mapping.address)
            .map(|unknown| &unknown.entry)
            .collect();
        if kept.is_empty() || !mapping.map.block {
            continue;
        }
        let column = column_at(source.as_str(), mapping.node.start);
        let mut present = HashSet::new();
        let mut end = 0;
        for (position, (key, value)) in mapping.map.entries.iter().enumerate() {
            end = line_after(&source, mapping.node.start, value.end.max(key.end));
            let name = key_name(&source, key);
            let same_key: Vec<&Entry> = kept
                .iter()
                .copied()
                .filter(|entry| entry.key == name)
                .collect();
            // The type wrote the key itself, from a value it holds but does
            // not declare: the text it was read as takes its place, unless
            // an alias in it would point at nothing.
            if same_key
                .iter()
                .any(|entry| foreign_alias(entry, &defined).is_some())
            {
                present.insert(name);
                continue;
            }
            let Some(last) = same_key.last() else {
                continue;
            };
            let start = if position == 0 {
                mapping.node.start
            } else {
                first_on_its_line(source.as_str(), key.start)
            };
            let mut with = String::new();
            for (nth, entry) in same_key.iter().enumerate() {
                if nth > 0 {
                    with.push_str(&" ".repeat(column));
                }
                push_line(&mut with, &indented(&entry.text, column));
                defined.extend(entry.anchors.iter().copied());
            }
            changes.push(Change {
                replacement: Replacement {
                    at: source.original_offset(start)..end,
                    with,
                },
                terminated: last.text.ends_with('\n'),
            });
            present.insert(name);
        }
        for entry in kept {
            if present.contains(&entry.key) {
                continue;
            }
            if let Some(alias) = foreign_alias(entry, &defined) {
                return Err(foreign_alias_error(&entry.key, alias));
            }
            let mut with = " ".repeat(column);
            push_line(&mut with, &indented(&entry.text, column));
            defined.extend(entry.anchors.iter().copied());
            changes.push(Change {
                replacement: Replacement { at: end..end, with },
                terminated: entry.text.ends_with('\n'),
            });
        }
    }
    if changes.is_empty() {
        return Ok(written.to_vec());
    }
    // A mapping comes after those inside it, so of two changes at one place
    // the inner one is made first.
    changes.sort_by_key(|change| change.replacement.at.start);
    let ends_unterminated = changes
        .last()
        .is_some_and(|last| last.replacement.at.end == text.len() && !last.terminated);
    let mut placed = Rewritten::new(&text);
    placed.apply(changes.into_iter().map(|change| change.replacement));
    let placed = placed.as_str();
    let placed = placed
        .strip_suffix('\n')
        .filter(|_| ends_unterminated)
        .unwrap_or(placed);
    let mut entries = entries_of_serialized(placed)?.unwrap_or_default();
    // Anchors are numbered within the text they were read from: these must
    // not be taken for those of the entries that follow.
    let used = others
        .iter()
        .flat_map(|entry| {
            let aliased = entry.aliases.iter().map(|(id, _)| id);
            entry.anchors.iter().chain(aliased)
        })
        .max()
        .copied()
        .unwrap_or(0);
    for entry in &mut entries {
        // A block scalar that ran into the end of the frontmatter ends this
        // one the same way.
        entry.empty_line_when_last &= entry.text.ends_with('\n');
        for anchor in &mut entry.anchors {
            *anchor += used;
        }
        for (anchor, _) in &mut entry.aliases {
            *anchor += used;
        }
    }
    Ok(entries)
}

/// One change [`placed`] makes to the text it is given.
struct Change {
    replacement: Replacement,
    /// Whether the last entry it writes ends in a line break of its own.
    terminated: bool,
}

/// The first alias in `entry` of an anchor neither in it nor in `defined`,
/// as written.
fn foreign_alias<'e>(entry: &'e Entry, defined: &HashSet<usize>) -> Option<&'e str> {
    entry
        .aliases
        .iter()
        .find(|(id, _)| !defined.contains(id) && !entry.anchors.contains(id))
        .map(|(_, alias)| alias.as_str())
}

/// Where in the original the line after a value starts, the value being the
/// one that ends at `end` in a mapping that starts at `start`.
fn line_after(text: &Rewritten<'_>, start: usize, end: usize) -> usize {
    let end = content_end(text, start, end);
    if text.original[..end].ends_with('\n') {
        end
    } else {
        text.original[end..]
            .find('\n')
            .map_or(text.original.len(), |at| end + at + 1)
    }
}

/// Adds `entry` to `text`, with a line break after it unless it ends in one.
fn push_line(text: &mut String, entry: &str) {
    text.push_str(entry);
    if !entry.ends_with('\n') {
        text.push('\n');
    }
}

/// `entry`, the text of an entry at column 0, as it reads at `column`: every
/// line after the first is indented by that much, an empty one excepted.
fn indented(entry: &str, column: usize) -> String {
    let pad = " ".repeat(column);
    let mut text = String::with_capacity(entry.len());
    let mut chars = entry.chars().peekable();
    while let Some(ch) = chars.next() {
        text.push(ch);
        // The reader takes U+2028 and U+2029 for line breaks too.
        if matches!(ch, '\n' | '\u{2028}' | '\u{2029}')
            && chars.peek().is_some_and(|next| *next != '\n')
        {
            text.push_str(&pad);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::super::{UnknownKeys, read_entries, write_entries};
    use super::*;

    /// `items` is a list told apart by `id`, each with a tagged `at`;
    /// `log` is a list told apart by position; `one` is a single mapping.
    const NESTED: &[Nested] = &[
        Nested {
            key: "one",
            keys: NestedKeys::Struct(|| &["a", "b"]),
            same: Same::Keys(&["a"]),
            nested: &[],
        },
        Nested {
            key: "items",
            keys: NestedKeys::Struct(|| &["id", "at", "text"]),
            same: Same::Keys(&["id"]),
            nested: &[Nested {
                key: "at",
                keys: NestedKeys::Tagged {
                    tag: "type",
                    variants: &[("line", &["line"]), ("quote", &["quote"])],
                },
                same: Same::Keys(&["type", "line", "quote"]),
                nested: &[],
            }],
        },
        Nested {
            key: "log",
            keys: NestedKeys::Struct(|| &["step"]),
            same: Same::Position,
            nested: &[],
        },
    ];

    /// Every undeclared nested key of `yaml`: the keys leading to it, and
    /// its text.
    fn undeclared(yaml: &str) -> Vec<(String, String)> {
        undeclared_in(&adjusted(yaml), NESTED)
            .unwrap()
            .into_iter()
            .map(|unknown| {
                let path: Vec<String> = unknown
                    .address
                    .iter()
                    .map(|step| match &step.identity {
                        Identity::Position(at) => format!("{}[{at}]", step.key),
                        Identity::Keys(keys) => {
                            let keys: Vec<&str> = keys
                                .iter()
                                .map(|key| key.as_deref().unwrap_or("-"))
                                .collect();
                            format!("{}[{}]", step.key, keys.join(","))
                        }
                    })
                    .collect();
                (path.join("."), unknown.entry.text)
            })
            .collect()
    }

    fn at(path: &str, text: &str) -> (String, String) {
        (path.to_string(), text.to_string())
    }

    #[test]
    fn a_block_mapping_s_undeclared_keys_are_found_as_written() {
        assert_eq!(
            undeclared(
                "one:\n  x: 1.10\n  a: v\n  m:\n    k: yes # kept\n    l: [0123,\n      b]\n  b: w\n  n: |\n    two\n\n    lines\n"
            ),
            [
                at("one[v]", "x: 1.10"),
                at("one[v]", "m:\n  k: yes # kept\n  l: [0123,\n    b]"),
                at("one[v]", "n: |\n  two\n\n  lines\n"),
            ]
        );
    }

    #[test]
    fn a_list_s_mappings_are_told_apart_by_what_their_type_says() {
        assert_eq!(
            undeclared(
                "items:\n- id: 1\n  x: a\n- y: b\n  id: 2\n  at: {type: line, line: 3, x: c}\n\
                 log:\n  - step: s\n  - step: s\n    x: d\n"
            ),
            [
                at("items[1]", "x: a"),
                at("items[2].at[line,3,-]", "x: c"),
                at("items[2]", "y: b"),
                at("log[1]", "x: d"),
            ]
        );
    }

    #[test]
    fn a_tag_decides_which_keys_are_declared() {
        assert_eq!(
            undeclared(
                "items:\n- id: 1\n  at:\n    type: line\n    line: 3\n    quote: q\n\
                 - id: 2\n  at:\n    type: new\n    line: 3\n"
            ),
            [
                // Declared by the other variant only, so no part of which
                // mapping this is either.
                at("items[1].at[line,3,-]", "quote: q"),
                at("items[2].at[new,-,-]", "line: 3"),
            ]
        );
    }

    #[test]
    fn a_flow_mapping_s_undeclared_keys_are_laid_out_as_block_entries() {
        assert_eq!(
            undeclared(
                "one: {a: v, 'x y': \"1.10\", l: [1,\n  2], n, e: , \"q\":z, t: !!str 1,\n  m: {k: v}}\n"
            ),
            [
                at("one[v]", "'x y': \"1.10\""),
                at("one[v]", "l: [1,\n  2]"),
                at("one[v]", "n:"),
                at("one[v]", "e:"),
                at("one[v]", "\"q\": z"),
                at("one[v]", "t: !!str 1"),
                at("one[v]", "m: {k: v}"),
            ]
        );
    }

    #[test]
    fn what_precedes_a_key_is_part_of_its_entry() {
        assert_eq!(
            undeclared(
                "items:\n- &k x: 1\n  id: 1\n  !!str y: 2\n  ? z\n  : 3\n- ? w\n  : 4\n  id: 2\n"
            ),
            [
                at("items[1]", "&k x: 1"),
                at("items[1]", "!!str y: 2"),
                at("items[1]", "? z\n: 3"),
                at("items[2]", "? w\n: 4"),
            ]
        );
    }

    #[test]
    fn quoted_keys_and_an_indented_frontmatter_read_the_same() {
        assert_eq!(
            undeclared("  \"one\":\n    'a': \"v\"\n    b: null\n    x:\n      - 1\n      - 2\n"),
            [at("one[v]", "x:\n  - 1\n  - 2")]
        );
    }

    #[test]
    fn a_mapping_and_a_value_told_by_an_alias_are_read_through_it() {
        assert_eq!(
            undeclared("name: &v v\none: &o\n  a: *v\n  x: 1\nitems: [*o]\n"),
            [
                at("one[v]", "x: 1"),
                at("items[-]", "a: *v"),
                at("items[-]", "x: 1"),
            ]
        );
    }

    #[test]
    fn mappings_with_equal_identities_are_paired_in_order() {
        let read = "items:\n- id: 1\n  x: first\n- id: 1\n  x: second\n";
        assert_eq!(
            put_back(read, "items:\n- id: 1\n  text: a\n- id: 1\n  text: b\n").unwrap(),
            "items:\n- id: 1\n  text: a\n  x: first\n- id: 1\n  text: b\n  x: second\n"
        );
    }

    /// What `written` is after the undeclared nested keys of `read` were
    /// put back into it.
    fn put_back(read: &str, written: &str) -> Result<String, FrontmatterError> {
        let entries = read_entries(read).unwrap().unwrap();
        let unknown = UnknownKeys::read(read, &entries, &["one", "items", "log"], NESTED)?;
        let written = read_entries(written).unwrap().unwrap();
        write_entries(&unknown.placed_in(written)?)
    }

    #[test]
    fn an_inner_mapping_s_keys_come_before_the_outer_one_s_at_the_same_end() {
        assert_eq!(
            put_back(
                "items:\n- id: 1\n  x: outer\n  at:\n    type: line\n    x: inner\n",
                "items:\n- id: 1\n  at:\n    type: line\n"
            )
            .unwrap(),
            "items:\n- id: 1\n  at:\n    type: line\n    x: inner\n  x: outer\n"
        );
    }

    #[test]
    fn a_key_the_type_wrote_from_a_value_it_does_not_declare_is_replaced() {
        assert_eq!(
            put_back(
                "items:\n- id: 1\n  at: {zed: 1.10, type: new, abc: 'q'}\n  text: t\n",
                "items:\n- id: 1\n  at:\n    abc: q\n    type: new\n    zed: 1.1\n  text: t\n"
            )
            .unwrap(),
            "items:\n- id: 1\n  at:\n    abc: 'q'\n    type: new\n    zed: 1.10\n  text: t\n"
        );
    }

    #[test]
    fn a_mapping_that_is_gone_takes_its_keys_with_it() {
        let read = "one:\n  a: v\n  x: 1\nitems:\n- id: 1\n  x: 2\n";
        for written in ["one:\n  a: w\nitems: []\n", "items:\n- id: 2\n"] {
            assert_eq!(put_back(read, written).unwrap(), written);
        }
    }

    #[test]
    fn an_alias_is_kept_only_where_its_anchor_is_written_before_it() {
        let read =
            "one:\n  a: &d v\n  x: &x 1\nitems:\n- id: 1\n  y: *x\n- id: 2\n  z: [&z 1, *z]\n";
        assert_eq!(
            put_back(read, "one:\n  a: v\nitems:\n- id: 1\n- id: 2\n").unwrap(),
            "one:\n  a: v\n  x: &x 1\nitems:\n- id: 1\n  y: *x\n- id: 2\n  z: [&z 1, *z]\n"
        );
        let err = put_back(read, "items:\n- id: 1\n").unwrap_err();
        assert!(err.problem().contains("`y`"), "{err}");
        assert!(err.problem().contains("`*x`"), "{err}");
        let declared = "one:\n  a: &d v\n  x: *d\n";
        let err = put_back(declared, "one:\n  a: v\n").unwrap_err();
        assert!(err.problem().contains("`*d`"), "{err}");
    }

    #[test]
    fn an_alias_in_a_key_the_type_wrote_itself_leaves_what_it_wrote() {
        // Written back sorted, the alias would come before its anchor.
        assert_eq!(
            put_back(
                "items:\n- id: 1\n  at: {type: new, zed: &z 1.10, abc: *z}\n",
                "items:\n- id: 1\n  at:\n    abc: 1.1\n    type: new\n    zed: 1.1\n"
            )
            .unwrap(),
            "items:\n- id: 1\n  at:\n    abc: 1.1\n    type: new\n    zed: &z 1.10\n"
        );
    }
}
