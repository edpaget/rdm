//! A frontmatter as a tree of nodes, each knowing where it lies in the
//! text: what the reading of nested keys walks.

use std::collections::HashMap;

use serde_saphyr::granit_parser::{Event, Parser, ScalarStyle, StructureStyle};

use super::{Rewritten, scalar_end};
use crate::error::FrontmatterError;

/// One value of a frontmatter, at any depth.
pub(super) struct Node {
    /// Where it starts in the adjusted text: at its first key or item for a
    /// block collection, past any anchor or tag for any other.
    pub(super) start: usize,
    /// Where its last content ends in the adjusted text.
    pub(super) end: usize,
    /// The anchor it defines, or `0`.
    pub(super) anchor: usize,
    pub(super) value: NodeValue,
}

/// What a [`Node`] holds.
pub(super) enum NodeValue {
    /// A scalar as the reader decodes it.
    Scalar {
        text: String,
        /// Whether it reads as null.
        null: bool,
        /// Whether it is a string whatever its text spells.
        quoted: bool,
    },
    /// An alias of the anchor with this id.
    Alias(usize),
    Map(Map),
    List(Vec<Node>),
}

/// The entries of a mapping, in the order they are written.
pub(super) struct Map {
    /// Whether it is written in block style.
    pub(super) block: bool,
    pub(super) entries: Vec<(Node, Node)>,
}

impl Node {
    /// The scalar's text, or `None` when the node is no scalar or reads as
    /// null.
    pub(super) fn scalar(&self) -> Option<&str> {
        match &self.value {
            NodeValue::Scalar {
                text, null: false, ..
            } => Some(text),
            _ => None,
        }
    }

    /// Hands `visit` this node and every node inside it.
    pub(super) fn visit<'n>(&'n self, visit: &mut impl FnMut(&'n Node)) {
        visit(self);
        match &self.value {
            NodeValue::Scalar { .. } | NodeValue::Alias(_) => {}
            NodeValue::Map(map) => {
                for (key, value) in &map.entries {
                    key.visit(visit);
                    value.visit(visit);
                }
            }
            NodeValue::List(items) => {
                for item in items {
                    item.visit(visit);
                }
            }
        }
    }
}

/// A frontmatter's nodes, from its root down.
pub(super) struct Tree {
    root: Option<Node>,
}

/// A collection still open while [`Tree::read`] walks the events.
struct Open {
    start: usize,
    anchor: usize,
    block: bool,
    /// The largest end of a node inside it.
    end: usize,
    contents: Contents,
}

enum Contents {
    Map {
        key: Option<Node>,
        entries: Vec<(Node, Node)>,
    },
    List(Vec<Node>),
}

impl Tree {
    /// Reads `text` in one walk over the parser's events.
    ///
    /// # Errors
    ///
    /// Returns a [`FrontmatterError`] if `text` is not YAML.
    pub(super) fn read(text: &Rewritten<'_>) -> Result<Tree, FrontmatterError> {
        let adjusted = text.as_str();
        let mut open: Vec<Open> = Vec::new();
        let mut root = None;
        for event in Parser::new_from_str(adjusted) {
            let (event, span) = event.map_err(|err| text.syntax_error(&err))?;
            let (Some(start), Some(end)) = (span.start.byte_offset(), span.end.byte_offset())
            else {
                return Err(FrontmatterError::new(
                    "cannot tell where a frontmatter value starts or ends",
                    None,
                ));
            };
            let node = match event {
                Event::Scalar {
                    value,
                    style,
                    anchor_id: anchor,
                    tag,
                    ..
                } => Node {
                    start,
                    end: scalar_end(adjusted, start, end),
                    anchor,
                    value: NodeValue::Scalar {
                        null: super::reads_as_null(&value, style, tag.as_deref()),
                        quoted: match &tag {
                            Some(tag) => tag.is_yaml_core_schema_tag("str"),
                            None => !matches!(style, ScalarStyle::Plain { .. }),
                        },
                        text: value.to_string(),
                    },
                },
                Event::Alias { anchor_id: id, .. } => Node {
                    start,
                    end,
                    anchor: 0,
                    value: NodeValue::Alias(id),
                },
                Event::MappingStart {
                    style,
                    anchor_id: anchor,
                    ..
                } => {
                    open.push(Open {
                        start,
                        anchor,
                        block: matches!(style, StructureStyle::Block),
                        end: start,
                        contents: Contents::Map {
                            key: None,
                            entries: Vec::new(),
                        },
                    });
                    continue;
                }
                Event::SequenceStart {
                    style,
                    anchor_id: anchor,
                    ..
                } => {
                    open.push(Open {
                        start,
                        anchor,
                        block: matches!(style, StructureStyle::Block),
                        end: start,
                        contents: Contents::List(Vec::new()),
                    });
                    continue;
                }
                Event::MappingEnd { .. } | Event::SequenceEnd { .. } => {
                    let Some(closed) = open.pop() else {
                        continue;
                    };
                    Node {
                        start: closed.start,
                        // A block collection's own end can sit at the next
                        // key; a flow one ends at its closing bracket.
                        end: if closed.block { closed.end } else { end },
                        anchor: closed.anchor,
                        value: match closed.contents {
                            Contents::Map { entries, .. } => NodeValue::Map(Map {
                                block: closed.block,
                                entries,
                            }),
                            Contents::List(items) => NodeValue::List(items),
                        },
                    }
                }
                _ => continue,
            };
            let Some(parent) = open.last_mut() else {
                root.get_or_insert(node);
                continue;
            };
            parent.end = parent.end.max(node.end);
            match &mut parent.contents {
                Contents::List(items) => items.push(node),
                Contents::Map { key, entries } => match key.take() {
                    None => *key = Some(node),
                    Some(key) => entries.push((key, node)),
                },
            }
        }
        Ok(Tree { root })
    }

    /// The top-level mapping, or `None` when the frontmatter is another
    /// value.
    pub(super) fn top(&self) -> Option<&Map> {
        match &self.root.as_ref()?.value {
            NodeValue::Map(map) => Some(map),
            _ => None,
        }
    }

    /// Every anchored node, by the anchor's id.
    pub(super) fn anchors(&self) -> HashMap<usize, &Node> {
        let mut anchors = HashMap::new();
        if let Some(root) = &self.root {
            root.visit(&mut |node| {
                if node.anchor != 0 {
                    anchors.insert(node.anchor, node);
                }
            });
        }
        anchors
    }
}

/// `node`, or the node it is an alias of.
pub(super) fn resolved<'t>(node: &'t Node, anchors: &HashMap<usize, &'t Node>) -> &'t Node {
    match node.value {
        NodeValue::Alias(id) => anchors.get(&id).copied().unwrap_or(node),
        _ => node,
    }
}
