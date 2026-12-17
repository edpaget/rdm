//! Respelling a document's bare reference entries as `rdm:` links, in
//! place.
//!
//! [`respell`] reads the reference fields a document's kind declares (see
//! [`ReferenceField`](crate::kind::ReferenceField)) and respells each bare
//! entry where it is written in the file, and nothing else: key order, the
//! quoting of other values, comments, keys no kind declares, line endings
//! and the body all stay byte for byte as they were. A tag on an entry
//! stays, and a block scalar keeps its indicator and indentation.
//!
//! An entry stands for the `<kind>/<id>` its field's relative template
//! makes of it; it is respelled `rdm:<kind>/<id>` when that is a document
//! link of the registry, and left alone when it is not (it names nothing a
//! link can spell) or is already an `rdm:` link — which is why a second
//! pass finds nothing to do. A field written as null names nothing.
//!
//! A bare entry whose value is read in more than one place is left as
//! written and reported instead ([`Respelling::skipped`]): one that defines
//! a YAML anchor or is an item of a list that does, and one that is an
//! alias. Respelling it in place would change every other value read
//! through the anchor, keys no kind declares included. So is a block scalar
//! written over more than one line.

use std::ops::Range;

use crate::error::{Error, Result};
use crate::frontmatter::{ReferenceStyle, Sharing, reference_scalars};
use crate::kind::{KindRegistry, Located};
use crate::link::{Link, parse_in};
use crate::store::RelPath;

/// Why a respelling leaves a bare reference as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// The entry defines a YAML anchor, or is an item of a list that does:
    /// respelling it would change every alias of it too.
    Anchored,
    /// The entry is a YAML alias: its value is written at the anchor, where
    /// respelling it would change every other alias of it too.
    Alias,
    /// The entry is a block scalar written over more than one line.
    MultiLineBlock,
}

impl SkipReason {
    /// The reason's name: `anchored`, `alias` or `multi-line-block`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            SkipReason::Anchored => "anchored",
            SkipReason::Alias => "alias",
            SkipReason::MultiLineBlock => "multi-line-block",
        }
    }
}

/// What respelling one document comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Respelling {
    /// The document's new text, when anything in it is respelled.
    pub text: Option<String>,
    /// The reference fields respelled, in the order they are written.
    pub fields: Vec<&'static str>,
    /// The bare entries left as written: each one's field, its value as
    /// read and why, in file order.
    pub skipped: Vec<(&'static str, String, SkipReason)>,
    /// Whether an entry of a field declaring
    /// [`link_floor`](crate::kind::ReferenceField::link_floor) is respelled.
    pub raises_floor: bool,
}

/// `text`, the document stored at `path` and located `at` among `kinds`,
/// with every bare entry of its kind's reference fields respelled as the
/// [module docs](self) describe.
///
/// A document of a kind `kinds` does not register, or that declares no
/// reference field, comes back unchanged.
///
/// # Errors
///
/// Returns [`Error::FrontmatterMissing`] when `text` has no frontmatter,
/// or [`Error::FrontmatterParse`] naming `path` when its frontmatter is not
/// YAML.
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::{Backlink, KindHooks, KindRegistry, KindSpec, Layout, ReferenceField, Roles};
/// use rdm_kernel::migrate::respell;
/// use rdm_kernel::store::RelPath;
///
/// let mut registry = KindRegistry::new();
/// registry.register(KindSpec {
///     name: "widget",
///     id: "{widget}",
///     layouts: &[Layout { name: "active", template: "projects/{project}/widgets/{widget}.md" }],
///     aliases: &[],
///     roles: Roles::default(),
///     references: &[ReferenceField {
///         field: "next",
///         rel: "precedes",
///         relative: "widget/{value}",
///         backlinks: Backlink::Hidden,
///         link_floor: false,
///     }],
///     view_check: None,
///     hooks: KindHooks::default(),
///     parts: None,
/// }).unwrap();
/// let path = RelPath::new("projects/p/widgets/a.md").unwrap();
/// let at = registry.classify(path.as_str()).unwrap();
/// let respelled = respell(&registry, &at, &path, "---\nnext: b\n---\n").unwrap();
/// assert_eq!(respelled.text.as_deref(), Some("---\nnext: rdm:widget/b\n---\n"));
/// assert_eq!(respelled.fields, ["next"]);
/// ```
pub fn respell(
    kinds: &KindRegistry,
    at: &Located,
    path: &RelPath,
    text: &str,
) -> Result<Respelling> {
    let mut respelling = Respelling {
        text: None,
        fields: Vec::new(),
        skipped: Vec::new(),
        raises_floor: false,
    };
    let Some(kind) = kinds.kind(at.kind()) else {
        return Ok(respelling);
    };
    let references = kind.references();
    if references.is_empty() {
        return Ok(respelling);
    }
    let fields: Vec<&'static str> = references.iter().map(|r| r.field).collect();
    let bindings: Vec<(&str, &str)> = at
        .bindings()
        .iter()
        .map(|(var, value)| (*var, value.as_str()))
        .collect();

    let (yaml, _) = crate::markdown::split_frontmatter(text)?;
    let offset = yaml.as_ptr().addr() - text.as_ptr().addr();
    let found = reference_scalars(yaml, &fields)
        .map_err(|err| Error::FrontmatterParse(err.in_document(path.as_str())))?;
    let mut replacements: Vec<(Range<usize>, String)> = Vec::new();
    for scalar in found {
        if scalar.value.starts_with("rdm:") {
            continue;
        }
        let Some(reference) = references.iter().find(|r| r.field == scalar.field) else {
            continue;
        };
        let Some(target) = reference.relative_ref(&bindings, &scalar.value) else {
            continue;
        };
        let value = match parse_in(kinds, &format!("rdm:{target}")) {
            Ok(Link::Doc(doc)) => format!("rdm:{}", doc.label()),
            _ => continue,
        };
        let field = reference.field;
        let skip = match scalar.shared {
            Some(Sharing::Anchored) => Some(SkipReason::Anchored),
            Some(Sharing::Alias) => Some(SkipReason::Alias),
            None => None,
        };
        if let Some(reason) = skip {
            respelling.skipped.push((field, scalar.value, reason));
            continue;
        }
        let written = if scalar.style == ReferenceStyle::Block {
            if let Some(written) = block_spelled(&yaml[scalar.at.clone()], &scalar.value, &value) {
                written
            } else {
                respelling
                    .skipped
                    .push((field, scalar.value, SkipReason::MultiLineBlock));
                continue;
            }
        } else {
            spelled(&value, scalar.style)
        };
        if !respelling.fields.contains(&field) {
            respelling.fields.push(field);
        }
        respelling.raises_floor |= reference.link_floor;
        replacements.push((scalar.at.start + offset..scalar.at.end + offset, written));
    }
    if !replacements.is_empty() {
        let mut respelled = text.to_string();
        for (at, with) in replacements.into_iter().rev() {
            respelled.replace_range(at, &with);
        }
        respelling.text = Some(respelled);
    }
    Ok(respelling)
}

/// `value` written in `style`, a flow style, or double-quoted with YAML
/// escapes when that style cannot hold it.
fn spelled(value: &str, style: ReferenceStyle) -> String {
    let plain_safe = !value.is_empty()
        && !value.ends_with(':')
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '/' | ':' | '-'));
    match style {
        ReferenceStyle::Plain if plain_safe => value.to_string(),
        ReferenceStyle::SingleQuoted if !value.chars().any(needs_escape) => {
            format!("'{}'", value.replace('\'', "''"))
        }
        _ => double_quoted(value),
    }
}

/// Whether `ch` can only be written in a double-quoted scalar, escaped: a
/// control character (line breaks and tab included), a byte-order mark, a
/// Unicode line or paragraph separator, or a noncharacter. Matches rdm's
/// own writer, serde-saphyr 2.2.0 (`is_controll_which_needs_escaping`).
fn needs_escape(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{FEFF}' | '\u{2028}' | '\u{2029}' | '\u{FFFE}' | '\u{FFFF}'
        )
}

/// `value` as a YAML double-quoted scalar, escaped as serde-saphyr 2.2.0
/// (`src/ser/quoting.rs`, `escape_double_quoted`) escapes it.
fn double_quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\0' => out.push_str("\\0"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{b}' => out.push_str("\\v"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '\u{1b}' => out.push_str("\\e"),
            '\u{FEFF}' => out.push_str("\\uFEFF"),
            '\u{85}' => out.push_str("\\N"),
            '\u{2028}' => out.push_str("\\L"),
            '\u{2029}' => out.push_str("\\P"),
            c if u32::from(c) <= 0xFF
                && (c.is_control() || (0x7F..=0x9F).contains(&u32::from(c))) =>
            {
                out.push_str(&format!("\\x{:02X}", u32::from(c)));
            }
            c if u32::from(c) <= 0xFFFF && needs_escape(c) => {
                out.push_str(&format!("\\u{:04X}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The content of a block scalar written as `source` — its one line and the
/// line breaks after it — with the line respelled so that it reads `new`
/// where it read `old`; `None` when the block is not one line, or `new`
/// cannot be that line.
fn block_spelled(source: &str, old: &str, new: &str) -> Option<String> {
    let line = old.trim_end_matches('\n');
    let breaks = &old[line.len()..];
    let new_line = new.strip_suffix(breaks)?;
    let rest = source.strip_prefix(line)?;
    let one_line = !line.is_empty()
        && !line.contains('\n')
        && rest
            .chars()
            .all(|ch| matches!(ch, ' ' | '\t' | '\r' | '\n'));
    let fits = !new_line.is_empty()
        && !new_line.contains(['\n', '\r'])
        && !new_line.starts_with([' ', '\t'])
        && !new_line.ends_with([' ', '\t']);
    (one_line && fits).then(|| format!("{new_line}{rest}"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::kind::{Backlink, KindHooks, KindSpec, Layout, ReferenceField, Roles};

    const SHELF: KindSpec = KindSpec {
        name: "shelf",
        id: "{shelf}",
        layouts: &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/shelf.md",
        }],
        aliases: &[],
        roles: Roles {
            title: None,
            status: None,
            searchable: false,
            ref_keys: &[],
            commit: None,
            statuses: &[],
        },
        references: &[
            ReferenceField {
                field: "items",
                rel: "contains",
                relative: "item/{shelf}/{value}",
                backlinks: Backlink::Hidden,
                link_floor: true,
            },
            ReferenceField {
                field: "next",
                rel: "precedes",
                relative: "shelf/{value}",
                backlinks: Backlink::Hidden,
                link_floor: false,
            },
            ReferenceField {
                field: "about",
                rel: "about",
                relative: "{value}",
                backlinks: Backlink::Hidden,
                link_floor: false,
            },
        ],
        view_check: None,
        hooks: KindHooks::NONE,
        parts: None,
    };

    const ITEM: KindSpec = KindSpec {
        name: "item",
        id: "{shelf}/{item}",
        layouts: &[Layout {
            name: "active",
            template: "projects/{project}/shelves/{shelf}/{item}.md",
        }],
        aliases: &[],
        roles: SHELF.roles,
        references: &[],
        view_check: None,
        hooks: KindHooks::NONE,
        parts: None,
    };

    const PATH: &str = "projects/p/shelves/top/shelf.md";

    fn registry() -> KindRegistry {
        let mut registry = KindRegistry::new();
        registry.register(SHELF).unwrap();
        registry.register(ITEM).unwrap();
        registry
    }

    fn respelled(text: &str) -> Respelling {
        let kinds = registry();
        let path = RelPath::new(PATH).unwrap();
        let at = kinds.classify(PATH).unwrap();
        respell(&kinds, &at, &path, text).unwrap()
    }

    #[test]
    fn respells_a_bare_entry_of_every_declared_reference_field() {
        let text = "---\n# kept\nitems:\n- bolt\n- 'nut'\nnext: \"low\"\nabout: item/top/bolt\nother: bolt\n---\n\nbolt\n";
        let respelling = respelled(text);
        assert_eq!(
            respelling.text.as_deref(),
            Some(
                "---\n# kept\nitems:\n- rdm:item/top/bolt\n- 'rdm:item/top/nut'\nnext: \"rdm:shelf/low\"\nabout: rdm:item/top/bolt\nother: bolt\n---\n\nbolt\n"
            )
        );
        assert_eq!(respelling.fields, ["items", "next", "about"]);
        assert!(respelling.skipped.is_empty());
        assert!(respelling.raises_floor);
    }

    #[test]
    fn leaves_an_entry_no_link_spells() {
        // Already a link, a value with a `/` the item ID cannot hold, an
        // empty value, a kind no registry names, and a null.
        let text =
            "---\nitems:\n- rdm:item/top/bolt\n- a/b\n- ''\nabout: gadget/x\nnext: null\n---\n";
        let respelling = respelled(text);
        assert_eq!(respelling.text, None);
        assert!(respelling.fields.is_empty());
        assert!(respelling.skipped.is_empty());
        assert!(!respelling.raises_floor);
        // A document of an unregistered kind comes back unchanged.
        let kinds = registry();
        let path = RelPath::new(PATH).unwrap();
        let mut other = KindRegistry::new();
        other
            .register(KindSpec {
                name: "crate",
                id: "{shelf}",
                layouts: SHELF.layouts,
                aliases: &[],
                roles: Roles::default(),
                references: &[],
                view_check: None,
                hooks: KindHooks::default(),
                parts: None,
            })
            .unwrap();
        let at = other.classify(PATH).unwrap();
        let unchanged = respell(&kinds, &at, &path, "---\nitems: [bolt]\n---\n").unwrap();
        assert_eq!(unchanged.text, None);
    }

    #[test]
    fn skips_anchored_alias_and_multi_line_block_entries() {
        let text =
            "---\nitems: &shared\n- bolt\nnext: *shared\nabout: |\n  item/top/bolt\n  more\n---\n";
        let respelling = respelled(text);
        assert_eq!(respelling.text, None);
        assert_eq!(
            respelling.skipped,
            [
                ("items", "bolt".to_string(), SkipReason::Anchored),
                ("next", "bolt".to_string(), SkipReason::Alias),
                (
                    "about",
                    "item/top/bolt\nmore".to_string(),
                    SkipReason::MultiLineBlock
                ),
            ]
        );
        // A one-line block keeps its indicator and indentation.
        let block = respelled("---\nabout: |-\n  item/top/bolt\n---\n");
        assert_eq!(
            block.text.as_deref(),
            Some("---\nabout: |-\n  rdm:item/top/bolt\n---\n")
        );
    }

    #[test]
    fn raises_the_floor_only_for_a_link_floor_field() {
        assert!(!respelled("---\nnext: low\n---\n").raises_floor);
        assert!(respelled("---\nitems: [bolt]\n---\n").raises_floor);
        // A link-floor entry left as written raises nothing.
        assert!(!respelled("---\nitems: [a/b]\nnext: low\n---\n").raises_floor);
    }

    #[test]
    fn every_respelled_entry_reads_back_as_the_link_of_its_value() {
        // (spelling as written, the value it reads as)
        let rows: &[(&str, &str)] = &[
            ("'a\n\n  b'", "a\nb"),
            ("\"a\\nb\"", "a\nb"),
            ("a\tb", "a\tb"),
            ("\"a\\x7Fb\"", "a\u{7F}b"),
            ("\"a\\Lb\"", "a\u{2028}b"),
            ("a\"b", "a\"b"),
            ("'a''b'", "a'b"),
            ("'ab:'", "ab:"),
            ("' ab'", " ab"),
            ("phase-1-a", "phase-1-a"),
            ("'phase-1-a'", "phase-1-a"),
        ];
        for &(spelling, value) in rows {
            for original in [
                format!("---\nnext:\n- {spelling}\n---\n"),
                format!("---\nnext: [{spelling}]\n---\n"),
            ] {
                let read =
                    reference_scalars(original.split("---\n").nth(1).unwrap(), &["next"]).unwrap();
                assert_eq!(read[0].value, value, "{original:?}");
                let written = respelled(&original).text.unwrap();
                let (yaml, _) = crate::markdown::split_frontmatter(&written).unwrap();
                let found = reference_scalars(yaml, &["next"]).unwrap();
                assert_eq!(found.len(), 1, "{written:?}");
                assert_eq!(found[0].value, format!("rdm:shelf/{value}"), "{written:?}");
                let first = spelling.as_bytes()[0];
                let kept = match first {
                    b'"' => true,
                    b'\'' => !value.chars().any(needs_escape),
                    _ => false,
                };
                let respelled_first = yaml.as_bytes()[found[0].at.start];
                if kept {
                    assert_eq!(respelled_first, first, "{written:?}");
                } else if spelling == "phase-1-a" {
                    assert_eq!(respelled_first, b'r', "{written:?}");
                } else {
                    assert_eq!(respelled_first, b'"', "{written:?}");
                }
                assert_eq!(respelled(&written).text, None, "{written:?}");
            }
        }
    }

    #[test]
    fn spelled_quotes_a_value_its_style_cannot_hold() {
        // (original style, new value, expected spelling)
        let cases = [
            // A plain original whose new value is not plain-safe is
            // double-quoted.
            (
                ReferenceStyle::Plain,
                "rdm:phase/alpha/a b#c",
                "\"rdm:phase/alpha/a b#c\"",
            ),
            (
                ReferenceStyle::Plain,
                "rdm:roadmap/x:",
                "\"rdm:roadmap/x:\"",
            ),
            // A double-quoted original escapes `"` and `\`.
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:x\"y\\z",
                "\"rdm:x\\\"y\\\\z\"",
            ),
            // A single-quoted original doubles `'`.
            (ReferenceStyle::SingleQuoted, "rdm:it's", "'rdm:it''s'"),
            // A plain-safe value stays plain.
            (
                ReferenceStyle::Plain,
                "rdm:phase/alpha/phase-1-a",
                "rdm:phase/alpha/phase-1-a",
            ),
            // A character YAML cannot write raw is escaped, in double
            // quotes whatever the original style.
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:roadmap/be\nta",
                "\"rdm:roadmap/be\\nta\"",
            ),
            (
                ReferenceStyle::SingleQuoted,
                "rdm:roadmap/be\nta",
                "\"rdm:roadmap/be\\nta\"",
            ),
            (
                ReferenceStyle::SingleQuoted,
                "rdm:it's\u{7}",
                "\"rdm:it's\\a\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{7F}b",
                "\"rdm:a\\x7Fb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{85}b",
                "\"rdm:a\\Nb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{2028}b",
                "\"rdm:a\\Lb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{2029}b",
                "\"rdm:a\\Pb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{FEFF}b",
                "\"rdm:a\\uFEFFb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{9B}b",
                "\"rdm:a\\x9Bb\"",
            ),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:a\u{FFFE}b",
                "\"rdm:a\\uFFFEb\"",
            ),
            (ReferenceStyle::Plain, "rdm:a\tb", "\"rdm:a\\tb\""),
            (
                ReferenceStyle::DoubleQuoted,
                "rdm:\0\u{8}\u{b}\u{c}\r\u{1b}\u{1}",
                "\"rdm:\\0\\b\\v\\f\\r\\e\\x01\"",
            ),
        ];
        for (style, value, expected) in cases {
            let written = spelled(value, style);
            assert_eq!(written, expected, "{value} in {style:?}");
            let read: BTreeMap<String, String> =
                crate::frontmatter::from_frontmatter(&format!("title: {written}\n")).unwrap();
            assert_eq!(read["title"], value, "{written}");
        }
    }

    #[test]
    fn block_spelled_respells_only_a_one_line_block_it_can_keep_the_layout_of() {
        // (source, old value, new value, expected)
        let cases = [
            // One line, then its line breaks: the line is respelled and the
            // breaks kept.
            (
                "phase-1-a\n\n",
                "phase-1-a\n",
                "rdm:phase/alpha/phase-1-a\n",
                Some("rdm:phase/alpha/phase-1-a\n\n"),
            ),
            // More than one line.
            (
                "phase-1-a\nmore\n",
                "phase-1-a\nmore\n",
                "rdm:phase/alpha/phase-1-a\nmore\n",
                None,
            ),
            // A new value without the line breaks the old one ends in.
            (
                "phase-1-a\n",
                "phase-1-a\n",
                "rdm:phase/alpha/phase-1-a",
                None,
            ),
            // A new line starting with whitespace would read as
            // indentation.
            (
                "phase-1-a\n",
                "phase-1-a\n",
                " rdm:phase/alpha/phase-1-a\n",
                None,
            ),
            // A new line ending in whitespace.
            (
                "phase-1-a\n",
                "phase-1-a\n",
                "rdm:phase/alpha/phase-1-a \n",
                None,
            ),
        ];
        for (source, old, new, expected) in cases {
            assert_eq!(
                block_spelled(source, old, new).as_deref(),
                expected,
                "{source:?} {old:?} -> {new:?}"
            );
        }
    }
}
