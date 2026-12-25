//! The rendering vocabulary an operation's output is described in for a
//! person: a [`View`] of [`Block`]s — headings, key/value fields, tables,
//! lists, text, a document body, quoted text, trees and next-step hints.
//!
//! An extension builds a view from an operation's output
//! ([`Extension::view`](crate::extension::Extension::view)); an adapter
//! renders it with [`View::text`] or [`View::markdown`], so every
//! extension's output reads the same way. A view describes structure, never
//! formatting: no extension writes free text for a terminal. `--format
//! json` and `--format table` never go through a view — they come from the
//! output itself.
//!
//! # Rendering
//!
//! Blocks are separated by one blank line, and every line ends with a line
//! feed.
//!
//! | Block | Text | Markdown |
//! |---|---|---|
//! | heading | `# text` (one `#` per level) | `# text` |
//! | fields | `Label: value` lines | `- **Label:** value` lines |
//! | table | a header row and padded columns, two spaces apart | a GFM pipe table, `\|` escaped, line breaks as spaces |
//! | list | one item per line | `- item` lines |
//! | text | the text | the text |
//! | body | verbatim | verbatim |
//! | quote | each line as `  > line` (`  >` when empty) | each line as `> line` (`>` when empty) |
//! | tree | one line per item, `├── ` (`└── ` for the last) before it, its children under `│   ` (`    ` below the last), a note as ` [note]` | nested `- **text**` lines, two spaces a level, a note as `` `note` `` after the text |
//! | hint | `<label>: <command>`, else `Hint: <text>` | ``> **<label>:** `<command>` ``, else `> **Hint:** <text>` |
//!
//! A table with no rows prints its `empty` text when it has one and nothing
//! otherwise. A hint's next step names an operation and its input; the
//! adapter spells it as its own command ([`Spell`]), and when it cannot the
//! hint's text is printed instead. A spelled step is labelled with the
//! hint's `label`, `Next` when it has none (`Prev` for a step back, say).
//!
//! # Examples
//!
//! ```
//! use rdm_host::view::{NoSpell, View};
//!
//! let view = View::new()
//!     .heading(1, "Fix the parser")
//!     .fields([("Status", "open"), ("Priority", "high")])
//!     .body("It drops the last line.");
//! assert_eq!(
//!     view.text(&NoSpell),
//!     "# Fix the parser\n\nStatus: open\nPriority: high\n\nIt drops the last line.\n"
//! );
//! assert_eq!(
//!     view.markdown(&NoSpell),
//!     "# Fix the parser\n\n- **Status:** open\n- **Priority:** high\n\nIt drops the last line.\n"
//! );
//! ```

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An operation's output described for a person: its blocks, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    /// The blocks, in order.
    #[serde(default)]
    pub blocks: Vec<Block>,
}

/// One block of a [`View`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "block", rename_all = "kebab-case")]
pub enum Block {
    /// A heading, of level 1 to 6.
    Heading {
        /// Its level: 1 is the document's title.
        level: u8,
        /// Its text.
        text: String,
    },
    /// Key/value fields: a record's metadata.
    Fields {
        /// The fields, in order.
        fields: Vec<Field>,
    },
    /// A table.
    Table {
        /// The column headers.
        columns: Vec<String>,
        /// The rows, each one cell per column.
        rows: Vec<Vec<String>>,
        /// What to print when there are no rows; nothing when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        empty: Option<String>,
    },
    /// A list of items.
    List {
        /// The items, in order.
        items: Vec<String>,
    },
    /// One sentence or paragraph.
    Text {
        /// The text.
        text: String,
    },
    /// A document body, printed verbatim.
    Body {
        /// The body.
        text: String,
    },
    /// Quoted source text: what a comment anchors to, say.
    Quote {
        /// The quoted text.
        text: String,
    },
    /// A hierarchy: items, each with its children (a project's roadmaps and
    /// their phases, say).
    Tree {
        /// The top-level items, in order.
        items: Vec<TreeItem>,
    },
    /// A hint at what to do next.
    Hint {
        /// The hint, printed when the next step cannot be spelled.
        text: String,
        /// The next step, as an operation the adapter spells as its own
        /// command.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<NextStep>,
        /// What a spelled next step is labelled; `Next` when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
}

/// The label of a spelled next step whose hint names none.
const NEXT_LABEL: &str = "Next";

/// One field of a [`Block::Fields`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    /// Its label.
    pub label: String,
    /// Its value.
    pub value: String,
}

/// One item of a [`Block::Tree`]: its text, a note beside it (a status,
/// say), and its children.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeItem {
    /// Its text.
    pub text: String,
    /// The note beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Its children, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TreeItem>,
}

impl TreeItem {
    /// An item of `text`, with no note and no children.
    #[must_use]
    pub fn new(text: impl Into<String>) -> TreeItem {
        TreeItem {
            text: text.into(),
            note: None,
            children: Vec::new(),
        }
    }

    /// The item with note `note`.
    #[must_use]
    pub fn note(mut self, note: impl Into<String>) -> TreeItem {
        self.note = Some(note.into());
        self
    }

    /// The item with `children`.
    #[must_use]
    pub fn children(mut self, children: Vec<TreeItem>) -> TreeItem {
        self.children = children;
        self
    }
}

/// `items` drawn as text, under `prefix`: `├── ` before each but the last,
/// `└── ` before it, and its children under `│   ` (or `    ` below the
/// last), a note as ` [note]`.
fn text_tree(items: &[TreeItem], prefix: &str, out: &mut String) {
    for (index, item) in items.iter().enumerate() {
        let last = index + 1 == items.len();
        let connector = if last { "└── " } else { "├── " };
        out.push_str(&format!("{prefix}{connector}{}", item.text));
        if let Some(note) = &item.note {
            out.push_str(&format!(" [{note}]"));
        }
        out.push('\n');
        let continued = if last { "    " } else { "│   " };
        text_tree(&item.children, &format!("{prefix}{continued}"), out);
    }
}

/// `items` drawn as a markdown list nested `depth` levels deep, two spaces
/// a level: `- **text**`, a note as `` `note` `` after it.
fn markdown_tree(items: &[TreeItem], depth: usize, out: &mut String) {
    for item in items {
        out.push_str(&format!("{}- **{}**", "  ".repeat(depth), item.text));
        if let Some(note) = &item.note {
            out.push_str(&format!(" `{note}`"));
        }
        out.push('\n');
        markdown_tree(&item.children, depth + 1, out);
    }
}

/// A next step: an operation and the input to call it with
/// ([`Block::Hint`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextStep {
    /// The operation.
    pub op: String,
    /// Its input.
    #[serde(default)]
    pub input: Value,
}

/// How an adapter spells a [`NextStep`] as one of its own commands.
pub trait Spell {
    /// The command that calls `op` with `input`, or `None` when the adapter
    /// has none.
    fn spell(&self, op: &str, input: &Value) -> Option<String>;
}

/// A speller with no commands: every hint prints its text.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoSpell;

impl Spell for NoSpell {
    fn spell(&self, _: &str, _: &Value) -> Option<String> {
        None
    }
}

/// `text` safe in a markdown table cell: `|` escaped, line breaks as
/// spaces.
fn markdown_cell(text: &str) -> String {
    text.replace('|', "\\|")
        .replace("\r\n", " ")
        .replace(['\n', '\r'], " ")
}

/// `rows` as a GFM pipe table under `header`.
fn pipe_table(header: &[String], rows: &[Vec<String>]) -> String {
    let line = |cells: &[String]| {
        let cells: Vec<String> = cells.iter().map(|cell| markdown_cell(cell)).collect();
        format!("| {} |\n", cells.join(" | "))
    };
    let mut out = line(header);
    out.push_str(&format!("|{}\n", vec![" --- |"; header.len()].concat()));
    for row in rows {
        out.push_str(&line(row));
    }
    out
}

/// `rows` under `header`, columns padded and two spaces apart, the last
/// unpadded and every line's trailing space trimmed.
fn padded_table(header: &[String], rows: &[Vec<String>]) -> String {
    let widths: Vec<usize> = (0..header.len())
        .map(|index| {
            std::iter::once(&header[index])
                .chain(rows.iter().filter_map(|row| row.get(index)))
                .map(|text| text.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let line = |cells: &[String]| {
        let mut out = String::new();
        for (index, text) in cells.iter().enumerate() {
            out.push_str(text);
            if index + 1 < cells.len() {
                let width = widths.get(index).copied().unwrap_or(0);
                out.push_str(&" ".repeat(width.saturating_sub(text.chars().count()) + 2));
            }
        }
        format!("{}\n", out.trim_end())
    };
    let mut out = line(header);
    for row in rows {
        out.push_str(&line(row));
    }
    out
}

/// `text` with a final line feed.
fn line_ended(text: &str) -> String {
    if text.is_empty() || text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}\n")
    }
}

/// Which flavor a view renders in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flavor {
    Text,
    Markdown,
}

impl Block {
    /// The block rendered in `flavor`, every line ended; empty when it
    /// prints nothing.
    fn render(&self, flavor: Flavor, spell: &dyn Spell) -> String {
        match self {
            Block::Heading { level, text } => {
                format!("{} {text}\n", "#".repeat(usize::from((*level).clamp(1, 6))))
            }
            Block::Fields { fields } => fields
                .iter()
                .map(|Field { label, value }| match flavor {
                    Flavor::Text => format!("{label}: {value}\n"),
                    Flavor::Markdown => format!("- **{label}:** {value}\n"),
                })
                .collect(),
            Block::Table {
                columns,
                rows,
                empty,
            } => {
                if rows.is_empty() {
                    return empty.as_deref().map(line_ended).unwrap_or_default();
                }
                match flavor {
                    Flavor::Text => padded_table(columns, rows),
                    Flavor::Markdown => pipe_table(columns, rows),
                }
            }
            Block::List { items } => items
                .iter()
                .map(|item| match flavor {
                    Flavor::Text => format!("{item}\n"),
                    Flavor::Markdown => format!("- {item}\n"),
                })
                .collect(),
            Block::Text { text } | Block::Body { text } => line_ended(text),
            Block::Quote { text } => {
                let prefix = match flavor {
                    Flavor::Text => "  > ",
                    Flavor::Markdown => "> ",
                };
                text.lines()
                    .map(|line| match line {
                        "" => format!("{}\n", prefix.trim_end()),
                        line => format!("{prefix}{line}\n"),
                    })
                    .collect()
            }
            Block::Tree { items } => {
                let mut out = String::new();
                match flavor {
                    Flavor::Text => text_tree(items, "", &mut out),
                    Flavor::Markdown => markdown_tree(items, 0, &mut out),
                }
                out
            }
            Block::Hint { text, next, label } => {
                let spelled = next
                    .as_ref()
                    .and_then(|next| spell.spell(&next.op, &next.input));
                let label = label.as_deref().unwrap_or(NEXT_LABEL);
                match (flavor, spelled) {
                    (Flavor::Text, Some(command)) => format!("{label}: {command}\n"),
                    (Flavor::Text, None) => format!("Hint: {text}\n"),
                    (Flavor::Markdown, Some(command)) => format!("> **{label}:** `{command}`\n"),
                    (Flavor::Markdown, None) => format!("> **Hint:** {text}\n"),
                }
            }
        }
    }
}

impl View {
    /// An empty view.
    #[must_use]
    pub fn new() -> View {
        View::default()
    }

    /// The view with `block` appended.
    #[must_use]
    pub fn push(mut self, block: Block) -> View {
        self.blocks.push(block);
        self
    }

    /// The view with a heading of `level` appended.
    #[must_use]
    pub fn heading(self, level: u8, text: impl Into<String>) -> View {
        self.push(Block::Heading {
            level,
            text: text.into(),
        })
    }

    /// The view with a fields block of `fields`, label then value, appended.
    #[must_use]
    pub fn fields<L: Into<String>, V: Into<String>>(
        self,
        fields: impl IntoIterator<Item = (L, V)>,
    ) -> View {
        self.push(Block::Fields {
            fields: fields
                .into_iter()
                .map(|(label, value)| Field {
                    label: label.into(),
                    value: value.into(),
                })
                .collect(),
        })
    }

    /// The view with a table appended, printing `empty` when it has no rows.
    #[must_use]
    pub fn table(
        self,
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
        empty: Option<String>,
    ) -> View {
        self.push(Block::Table {
            columns,
            rows,
            empty,
        })
    }

    /// The view with a list of `items` appended.
    #[must_use]
    pub fn list(self, items: Vec<String>) -> View {
        self.push(Block::List { items })
    }

    /// The view with a sentence or paragraph appended.
    #[must_use]
    pub fn paragraph(self, text: impl Into<String>) -> View {
        self.push(Block::Text { text: text.into() })
    }

    /// The view with a document body appended.
    #[must_use]
    pub fn body(self, text: impl Into<String>) -> View {
        self.push(Block::Body { text: text.into() })
    }

    /// The view with quoted source text appended.
    #[must_use]
    pub fn quote(self, text: impl Into<String>) -> View {
        self.push(Block::Quote { text: text.into() })
    }

    /// The view with a tree of `items` appended.
    #[must_use]
    pub fn tree(self, items: Vec<TreeItem>) -> View {
        self.push(Block::Tree { items })
    }

    /// The view with a hint appended: `next`, spelled by the adapter, else
    /// `text`.
    #[must_use]
    pub fn hint(self, text: impl Into<String>, next: Option<NextStep>) -> View {
        self.push(Block::Hint {
            text: text.into(),
            next,
            label: None,
        })
    }

    /// The view with a hint appended whose spelled next step is labelled
    /// `label` (`Prev`, say) instead of `Next`; `text` when the adapter
    /// cannot spell it.
    #[must_use]
    pub fn hint_labelled(
        self,
        label: impl Into<String>,
        text: impl Into<String>,
        next: Option<NextStep>,
    ) -> View {
        self.push(Block::Hint {
            text: text.into(),
            next,
            label: Some(label.into()),
        })
    }

    fn render(&self, flavor: Flavor, spell: &dyn Spell) -> String {
        self.blocks
            .iter()
            .map(|block| block.render(flavor, spell))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The view as text for a person at a terminal: see the
    /// [module docs](self).
    #[must_use]
    pub fn text(&self, spell: &dyn Spell) -> String {
        self.render(Flavor::Text, spell)
    }

    /// The view as Markdown: see the [module docs](self).
    #[must_use]
    pub fn markdown(&self, spell: &dyn Spell) -> String {
        self.render(Flavor::Markdown, spell)
    }
}
