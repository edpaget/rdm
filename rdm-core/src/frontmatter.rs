//! The YAML frontmatter reader and writer.
//!
//! Every frontmatter read in rdm-core goes through [`read_entries`] or
//! [`read_typed_with_entries`] and every write through [`write_entries`],
//! and nothing outside this module names the YAML library, so the library
//! can change without touching a caller.
//!
//! The reader is `serde-saphyr`, a YAML 1.2 parser. The files in an existing
//! plan repo were written by `serde_yaml` (libyaml, YAML 1.1 flavoured), and
//! rdm promises that those files keep loading to the same model. Out of the
//! box the two disagree, so this module does two things on top of the
//! library:
//!
//! * [`options`] turns off the inference and strictness the old reader did
//!   not have;
//! * three text-level adjustments cover what no option reaches —
//!   [`line_separators_as_breaks`], [`strip_unterminated_block_scalar`] and
//!   [`quote_scalars_read_differently`].
//!
//! The reader is therefore handed a text that can differ from the one in the
//! file. Each adjustment states its changes as [`Replacement`]s and
//! [`Rewritten`] applies them, so a problem the reader finds is reported
//! where it is in the file rather than in the adjusted text. Each adjustment
//! is one pass over the text and the reader reads it once, so the work
//! grows with the length of the frontmatter and not with how much of it
//! needs adjusting.
//!
//! The writer is the same library's serializer, under [`writer_options`].
//! What it writes is rdm's on-disk format, which `docs/file-formats.md`
//! describes; a file the old writer wrote is rewritten in it the next time
//! rdm writes that file. [`serialized_entries`] cuts what the serializer
//! writes into its top-level entries.
//!
//! A frontmatter is held as its top-level [`Entry`]s, in the order they
//! were read: one walk over the parser's events finds each entry and keeps
//! the source text it has in the file, key through end of value; in a
//! frontmatter indented as a whole, every line of it is shifted left by
//! that indentation. [`write_entries`] writes those texts back, unchanged
//! and in order. A value is never parsed into a model and serialized again,
//! so `1.10` stays `1.10` and `0123456` stays `0123456`; nested mappings,
//! flow lists, quoting, tags and block scalars are kept as written. This is
//! how the generic [`Doc`](crate::doc::Doc) holds a frontmatter, and how a
//! typed document keeps the top-level keys its type does not declare —
//! another tool's annotation, a field a later rdm adds — as
//! [`UnknownKeys`].
//!
//! On top of the library the writer does one thing: it leaves an empty
//! line after a block scalar that ends the frontmatter with a line break,
//! so the reader does not take that line break for the one
//! `strip_unterminated_block_scalar` drops. Each entry carries whether it
//! asks for that line when it is last ([`Entry::empty_line_when_last`]):
//! an entry cut from the serializer's output asks when it ends in such a
//! block scalar, and one read from a file asks when its text ends in a line
//! break, so it reads back as it was read and a second write changes
//! nothing.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ops::Range;

use serde::de::{DeserializeOwned, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_saphyr::granit_parser::{Event, Parser, ScalarStyle, StructureStyle, Tag};
use serde_saphyr::{
    DuplicateKeyPolicy, Localizer, Location, MergeKeyPolicy, MessageFormatter,
    NonFiniteFloatPolicy, Options, SerializerOptions, SnippetMode, Span, UserMessageFormatter,
};

use crate::edge::{FieldPath, PathSegment};
use crate::error::FrontmatterError;

/// Reads `text`, the YAML between a document's `---` delimiters, into `T`.
///
/// Only tests read a bare value; this is [`from_frontmatter`] under the
/// name they use.
///
/// # Errors
///
/// As [`from_frontmatter`].
#[cfg(test)]
pub(crate) fn from_str<T: DeserializeOwned>(text: &str) -> Result<T, FrontmatterError> {
    from_frontmatter(text)
}

/// Reads `text`, the YAML between a document's `---` delimiters, into `T`.
///
/// # Errors
///
/// Returns a [`FrontmatterError`] carrying the problem and the line and
/// column it was found at, counted within `text` as it was given. It names
/// no document; the caller that knows the document adds it.
pub(crate) fn from_frontmatter<T: DeserializeOwned>(text: &str) -> Result<T, FrontmatterError> {
    let text = adjusted(text);
    serde_saphyr::from_str_with_options::<T>(text.as_str(), options())
        .map_err(|err| describe(&err, &text))
}

/// Reads `text`, the YAML between a document's `---` delimiters, into `T`,
/// and keeps every top-level entry as its source text.
///
/// `T` is read first, so a problem `T` finds is reported before one only
/// the walk over the entries would. A frontmatter that is not a mapping has
/// no entries.
///
/// # Errors
///
/// Returns a [`FrontmatterError`] carrying the problem and the line and
/// column it was found at, counted within `text` as it was given. It names
/// no document; the caller that knows the document adds it.
pub(crate) fn read_typed_with_entries<T: DeserializeOwned>(
    text: &str,
) -> Result<(T, Vec<Entry>), FrontmatterError> {
    let text = adjusted(text);
    let value = serde_saphyr::from_str_with_options::<T>(text.as_str(), options())
        .map_err(|err| describe(&err, &text))?;
    let entries = entries_of(&text)?.unwrap_or_default();
    Ok((value, entries))
}

/// Reads every top-level entry of `text`, the YAML between a document's
/// `---` delimiters, as its source text, in the order they are written; or
/// `None` when `text` is a value other than a mapping, which has no
/// entries.
///
/// # Errors
///
/// Returns a [`FrontmatterError`] carrying the problem and the line and
/// column it was found at, counted within `text` as it was given, if
/// `text` is not YAML.
pub(crate) fn read_entries(text: &str) -> Result<Option<Vec<Entry>>, FrontmatterError> {
    entries_of(&adjusted(text))
}

/// `text` with the adjustments that make the reader read it the way the
/// old reader did.
fn adjusted(text: &str) -> Rewritten<'_> {
    let mut text = Rewritten::new(text);
    text.apply(line_separators_as_breaks(text.as_str()));
    text.apply(strip_unterminated_block_scalar(text.as_str()));
    text.apply(quote_scalars_read_differently(text.as_str()));
    text
}

/// Writes `value` as the YAML that goes between a document's `---`
/// delimiters.
///
/// The text ends with a line break. When the last value in it is a block
/// scalar whose value ends in a line break, an empty line follows it:
/// frontmatter reaches [`from_str`] without the line break before the
/// closing `---`, and without the empty line the scalar would run into the
/// end of the text and be read one line break short.
///
/// Documents are written through [`write_entries`]; this writes a bare
/// value, which only tests do. A mapping is written through it too; any
/// other value — a bare scalar, a list — has no entries and is written as
/// the serializer writes it, under the same rule.
///
/// # Errors
///
/// Returns a [`FrontmatterError`] carrying the serializer's description of
/// the problem, with no position, if `value` cannot be written as YAML.
#[cfg(test)]
pub(crate) fn to_string<T: Serialize>(value: &T) -> Result<String, FrontmatterError> {
    let mut text = serialized(value)?;
    match entries_of_serialized(&text)? {
        Some(entries) if !entries.is_empty() => write_entries(&entries),
        _ => {
            if last_block_scalar_kept_break(&text).is_some() {
                text.push('\n');
            }
            Ok(text)
        }
    }
}

/// `value` as the serializer writes it, under [`writer_options`].
fn serialized<T: Serialize>(value: &T) -> Result<String, FrontmatterError> {
    serde_saphyr::to_string_with_options(value, writer_options())
        .map_err(|err| FrontmatterError::new(err.to_string(), None))
}

/// The top-level entries of `text`, written by the serializer, each asking
/// for an empty line after it when it is last if it ends in a block scalar
/// whose value ends in a line break; or `None` when `text` is not a
/// mapping.
fn entries_of_serialized(text: &str) -> Result<Option<Vec<Entry>>, FrontmatterError> {
    let mut entries = read_entries(text)?;
    for entry in entries.iter_mut().flatten() {
        entry.empty_line_when_last = last_block_scalar_kept_break(&entry.text).is_some();
    }
    Ok(entries)
}

/// Writes `value`, a frontmatter type, as the YAML that goes between a
/// document's `---` delimiters, and cuts it into its top-level entries.
///
/// Written with [`write_entries`], the entries give back what the
/// serializer wrote, with an empty line after a block scalar that ends it
/// with a line break.
///
/// # Errors
///
/// Returns a [`FrontmatterError`] with no position if `value` cannot be
/// written as YAML, or is written as a value other than a mapping.
pub(crate) fn serialized_entries<T: Serialize>(value: &T) -> Result<Vec<Entry>, FrontmatterError> {
    entries_of_serialized(&serialized(value)?)?.ok_or_else(|| {
        FrontmatterError::new("cannot write: the frontmatter is not a mapping", None)
    })
}

/// Writes `entries` as the YAML that goes between a document's `---`
/// delimiters: each entry's text, in order, on lines of its own.
///
/// The text ends with a line break. When the last entry asks for it
/// ([`Entry::empty_line_when_last`]), an empty line follows: frontmatter
/// reaches the reader without the line break before the closing `---`, and
/// without the empty line a block scalar ending the text would run into its
/// end and be read one line break short. An entry read from a file whose
/// text does not end in a line break ran into the end of the frontmatter
/// it was read from, and ends this one the same way.
///
/// # Errors
///
/// Returns a [`FrontmatterError`] with no position if an entry refers by
/// alias to an anchor on an entry that is not among `entries` — one on a
/// key a typed document declares, which rdm writes without its anchor — so
/// the alias would be left pointing at nothing.
pub(crate) fn write_entries(entries: &[Entry]) -> Result<String, FrontmatterError> {
    if let Some(entry) = entries.iter().find(|e| e.foreign_alias.is_some()) {
        let alias = entry.foreign_alias.as_deref().unwrap_or_default();
        return Err(FrontmatterError::new(
            format!(
                "cannot rewrite: unknown key `{}` refers to anchor `{alias}` on a key rdm \
                 rewrites; inline the value or move the anchor",
                entry.key
            ),
            None,
        ));
    }
    let mut text = String::new();
    for entry in entries {
        text.push_str(&entry.text);
        if !entry.text.ends_with('\n') {
            text.push('\n');
        }
    }
    if entries.last().is_some_and(|last| last.empty_line_when_last) {
        text.push('\n');
    }
    Ok(text)
}

/// The top-level frontmatter keys a document's type does not declare, each
/// kept as the source text of its entry — key through end of value — in
/// the order they were read.
///
/// rdm writes them back unchanged after the keys it declares, so a key
/// another tool (or a later rdm) added is not lost when rdm rewrites the
/// document. They are not parsed: a value keeps its exact spelling
/// (`1.10`, `0123456`, `yes`), quoting and layout.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnknownKeys {
    entries: Vec<Entry>,
}

impl UnknownKeys {
    /// Whether the document carried no key its type does not declare.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries, in the order they were read.
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// These keys, but for any `declared` names: what carries over to a
    /// document of another type, which reads those keys itself.
    ///
    /// A kept entry whose alias refers to an anchor only a dropped entry
    /// defined is marked as referring outside the unknown keys, so writing
    /// it fails rather than leave the alias pointing at nothing.
    pub(crate) fn undeclared_by(&self, declared: &[&str]) -> UnknownKeys {
        UnknownKeys::undeclared_in(&self.entries, declared)
    }

    /// The entries of `entries` whose key is not among `declared`: the
    /// part of a frontmatter a type that declares those keys does not read.
    ///
    /// A kept entry whose alias refers to an anchor only a dropped entry
    /// defined is marked as referring outside the unknown keys, as in
    /// [`UnknownKeys::undeclared_by`].
    pub(crate) fn undeclared_in(entries: &[Entry], declared: &[&str]) -> UnknownKeys {
        let mut defined = HashSet::new();
        let mut kept = Vec::new();
        for entry in entries {
            if declared.contains(&entry.key.as_str()) {
                continue;
            }
            let mut entry = entry.clone();
            if entry.foreign_alias.is_none() {
                entry.foreign_alias = entry
                    .aliases
                    .iter()
                    .find(|(id, _)| !defined.contains(id) && !entry.anchors.contains(id))
                    .map(|(_, alias)| alias.clone());
            }
            defined.extend(entry.anchors.iter().copied());
            kept.push(entry);
        }
        UnknownKeys { entries: kept }
    }
}

/// One top-level entry of a frontmatter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The key, as the reader read it.
    key: String,
    /// The entry's source text, key through end of value, with its line
    /// breaks written as line feeds and, when the frontmatter is indented
    /// as a whole, every line shifted left by that indentation.
    text: String,
    /// An alias in the entry, as written (`*base`), that refers to an
    /// anchor on no entry written with it.
    foreign_alias: Option<String>,
    /// The anchors the entry defines.
    anchors: Vec<usize>,
    /// The aliases in the entry: the anchor each refers to, and the alias
    /// as written.
    aliases: Vec<(usize, String)>,
    /// Whether an empty line follows the entry when it ends the
    /// frontmatter. An entry read from a file asks for one when its text
    /// ends in a line break; one cut from the serializer's output, when it
    /// ends in a block scalar whose value ends in a line break.
    empty_line_when_last: bool,
}

impl Entry {
    /// The key, as the reader read it.
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// The entry's source text, key through end of value.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }
}

/// The entry of the top-level mapping being walked.
struct Capture {
    /// The key once its node is complete.
    key: Option<String>,
    /// Where the key node starts, in the adjusted text.
    start: usize,
    /// Where the entry's last content ends, in the adjusted text.
    end: usize,
    /// Anchors defined in the entry.
    anchors: Vec<usize>,
    /// Aliases in the entry, with the anchor each refers to.
    aliases: Vec<(usize, String)>,
    /// The first alias in the entry to an anchor on no entry before it or
    /// in it.
    foreign_alias: Option<String>,
}

/// Finds every top-level entry of `text` and keeps the source text it has
/// in the original, or returns `None` when `text` is a value other than a
/// mapping.
///
/// The walk is over the adjusted text, the one the reader read, so it sees
/// the key structure serde saw; each place it finds is traced back to the
/// original, and the text is cut from there.
fn entries_of(text: &Rewritten<'_>) -> Result<Option<Vec<Entry>>, FrontmatterError> {
    let adjusted = text.as_str();
    let mut open: Vec<StructureStyle> = Vec::new();
    let mut top = None;
    let mut entry: Option<Capture> = None;
    let mut kept_anchors = HashSet::new();
    let mut entries = Vec::new();

    for event in Parser::new_from_str(adjusted) {
        let (event, span) = event.map_err(|err| {
            let at = err.marker().byte_offset();
            FrontmatterError::new(
                err.to_string(),
                at.map(|at| position_at(text.original, text.original_offset(at))),
            )
        })?;
        let (Some(start), Some(end)) = (span.start.byte_offset(), span.end.byte_offset()) else {
            return Err(FrontmatterError::new(
                "cannot tell where a frontmatter key starts or ends",
                None,
            ));
        };
        let is_node = matches!(
            event,
            Event::Scalar(..)
                | Event::Alias(_)
                | Event::SequenceStart(..)
                | Event::MappingStart(..)
        );
        if open.is_empty() {
            match event {
                Event::MappingStart(style, ..) => {
                    top = Some(style);
                    open.push(style);
                }
                // The frontmatter is not a mapping, so it has no entries.
                _ if is_node => return Ok(None),
                _ => {}
            }
            continue;
        }
        if open.len() == 1 && is_node && entry.is_none() {
            entry = Some(Capture {
                key: None,
                start,
                end: start,
                anchors: Vec::new(),
                aliases: Vec::new(),
                foreign_alias: None,
            });
        }

        let mut closed = None;
        match &event {
            Event::SequenceStart(style, ..) | Event::MappingStart(style, ..) => open.push(*style),
            Event::SequenceEnd | Event::MappingEnd => closed = open.pop(),
            _ => {}
        }
        let Some(capture) = entry.as_mut() else {
            continue;
        };
        match &event {
            Event::Scalar(_, _, anchor, _) => {
                capture.end = capture.end.max(scalar_end(adjusted, start, end));
                if *anchor != 0 {
                    capture.anchors.push(*anchor);
                }
            }
            Event::Alias(id) => {
                capture.end = capture.end.max(end);
                let alias = adjusted[start..end].to_string();
                let ours = kept_anchors.contains(id) || capture.anchors.contains(id);
                if !ours && capture.foreign_alias.is_none() {
                    capture.foreign_alias = Some(alias.clone());
                }
                capture.aliases.push((*id, alias));
            }
            Event::SequenceStart(_, anchor, _) | Event::MappingStart(_, anchor, _) => {
                if *anchor != 0 {
                    capture.anchors.push(*anchor);
                }
            }
            // A block collection's end can sit at the next key; a flow
            // collection ends at its closing bracket.
            Event::SequenceEnd | Event::MappingEnd => {
                if closed == Some(StructureStyle::Flow) {
                    capture.end = capture.end.max(end);
                }
            }
            _ => {}
        }

        // A node directly in the top-level mapping is complete once the
        // walk is back at that level.
        let completes = open.len() == 1
            && (matches!(event, Event::Scalar(..) | Event::Alias(_)) || closed.is_some());
        if !completes {
            continue;
        }
        if capture.key.is_none() {
            capture.key = Some(match &event {
                Event::Scalar(value, ..) => value.to_string(),
                _ => adjusted[capture.start..capture.end].to_string(),
            });
            continue;
        }
        let Some(Capture {
            key: Some(key),
            start,
            end,
            anchors,
            aliases,
            foreign_alias,
        }) = entry.take()
        else {
            continue;
        };
        let (start, indent) = if top == Some(StructureStyle::Block) {
            let start = first_on_its_line(adjusted, start);
            (start, indentation_at(adjusted, start))
        } else {
            (start, 0)
        };
        let mut source = &text.original[text.original_offset(start)..text.original_offset(end)];
        // A block scalar ends where the line after it starts its content,
        // so blanks there are that line's indentation, not the scalar's.
        if end < adjusted.len()
            && let Some(last_break) = source.rfind(['\n', '\r'])
            && source[last_break + 1..]
                .trim_start_matches([' ', '\t'])
                .is_empty()
        {
            source = &source[..=last_break];
        }
        kept_anchors.extend(anchors.iter().copied());
        let text = outdented(&source.replace("\r\n", "\n").replace('\r', "\n"), indent);
        entries.push(Entry {
            key,
            empty_line_when_last: text.ends_with('\n'),
            text,
            foreign_alias,
            anchors,
            aliases,
        });
    }
    Ok(Some(entries))
}

/// Where a scalar spanning `start..end` of `text` ends. An empty scalar —
/// the null of `key:` — is placed at the end of its key, so its entry runs
/// on past the `:` after it.
fn scalar_end(text: &str, start: usize, end: usize) -> usize {
    if start != end {
        return end;
    }
    let rest = &text[end..];
    let blanks = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    if rest[blanks..].starts_with(':') {
        end + blanks + 1
    } else {
        end
    }
}

/// The first byte of the line `at` is on in `text` that is not a blank, so
/// an entry starts with whatever precedes its key: an anchor, a tag, `? `.
fn first_on_its_line(text: &str, at: usize) -> usize {
    let line = text[..at].rfind(['\n', '\r']).map_or(0, |at| at + 1);
    let blanks = text[line..at].len() - text[line..at].trim_start_matches([' ', '\t']).len();
    line + blanks
}

/// How many spaces indent the line `at` is on in `text`, `at` being its
/// first byte that is not a blank: the column of the top-level mapping an
/// entry starting there belongs to.
fn indentation_at(text: &str, at: usize) -> usize {
    let line = text[..at].rfind(['\n', '\r']).map_or(0, |at| at + 1);
    text[line..at].bytes().filter(|&byte| byte == b' ').count()
}

/// `entry`, the text of a top-level entry of a mapping indented by
/// `indent` spaces, as it reads at column 0: each line after the first
/// gives up as many as `indent` of its leading spaces. The first starts at
/// the key, past the indentation already.
///
/// Every line keeps its indentation relative to the key, so a nested
/// collection keeps its shape and a block scalar's explicit indentation
/// indicator, which counts from the key's column, still counts right.
fn outdented(entry: &str, indent: usize) -> String {
    if indent == 0 {
        return entry.to_string();
    }
    let mut text = String::with_capacity(entry.len());
    let mut to_skip = 0;
    for ch in entry.chars() {
        if ch == ' ' && to_skip > 0 {
            to_skip -= 1;
            continue;
        }
        to_skip = 0;
        text.push(ch);
        // The reader takes U+2028 and U+2029 for line breaks too.
        if matches!(ch, '\n' | '\u{2028}' | '\u{2029}') {
            to_skip = indent;
        }
    }
    text
}

/// How a [`ReferenceScalar`] is written in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReferenceStyle {
    /// Bare, with no quotes.
    Plain,
    /// In single quotes.
    SingleQuoted,
    /// In double quotes.
    DoubleQuoted,
    /// A literal (`|`) or folded (`>`) block scalar.
    Block,
}

/// Why respelling a [`ReferenceScalar`] in place would change more than it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sharing {
    /// It defines an anchor, or is an item of a list that does: an alias of
    /// it elsewhere in the file reads whatever it is written as.
    Anchored,
    /// It is an alias, read from the anchor it names; respelling it means
    /// respelling that anchor.
    Alias,
}

/// One scalar of a top-level reference field, as [`reference_scalars`]
/// finds it in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReferenceScalar {
    /// The top-level key the scalar is the value of, or an item of.
    pub(crate) field: String,
    /// The scalar's value, as the reader reads it. An alias reads as the
    /// value its anchor names, or as written (`*name`) when that is not a
    /// scalar or a list of scalars.
    pub(crate) value: String,
    /// Where the scalar is written in the text given, quotes included and
    /// any tag or anchor before it not. A block scalar's place is its
    /// content, from its first line to the line breaks after its last; an
    /// alias's is the alias.
    pub(crate) at: Range<usize>,
    /// How it is written; [`ReferenceStyle::Plain`] for an alias.
    pub(crate) style: ReferenceStyle,
    /// Whether, and how, it shares its value with another place in the
    /// file.
    pub(crate) shared: Option<Sharing>,
}

/// Whether the reader reads a scalar `value`, written in `style` with
/// `tag`, as null: tagged `!!null`, or untagged, plain, and empty, `~`,
/// `null`, `Null` or `NULL`. Quoted, or tagged anything else, it reads as
/// what it says.
fn reads_as_null(value: &str, style: ScalarStyle, tag: Option<&Tag>) -> bool {
    match tag {
        Some(tag) => tag.is_yaml_core_schema_tag("null"),
        None => {
            matches!(style, ScalarStyle::Plain)
                && matches!(value, "" | "~" | "null" | "Null" | "NULL")
        }
    }
}

/// A collection open while [`reference_scalars`] walks the text.
struct OpenCollection {
    /// The anchor it defines, or `0`.
    anchor: usize,
    /// The values of the scalars directly in it, when it is a list.
    items: Option<Vec<String>>,
}

/// The collection open directly in the top-level mapping, while
/// [`reference_scalars`] walks it.
struct TopCollection {
    /// Whether it is a key rather than a value.
    is_key: bool,
    /// The key it is the value of, when it is a list.
    list_of: Option<String>,
    /// Whether it defines an anchor.
    anchored: bool,
}

/// Finds the scalars of the top-level keys in `fields` of `text`, the YAML
/// between a document's `---` delimiters: the value of a key whose value is
/// a scalar or an alias, and each scalar or alias item directly in a key
/// whose value is a list, block or flow. A collection nested in such a list
/// is passed over, and so is a scalar the reader reads as null (see
/// [`reads_as_null`]): it names nothing.
///
/// Each place is a byte range of `text` as it was given, so the scalar can
/// be respelled in the file without touching a byte around it. A scalar
/// whose value is also read somewhere else — through an anchor on it or on
/// its list, or because it is an alias — is marked
/// [`shared`](ReferenceScalar::shared).
///
/// # Errors
///
/// Returns a [`FrontmatterError`] if `text` is not YAML.
pub(crate) fn reference_scalars(
    text: &str,
    fields: &[&str],
) -> Result<Vec<ReferenceScalar>, FrontmatterError> {
    let text = adjusted(text);
    let adjusted = text.as_str();
    let mut open: Vec<OpenCollection> = Vec::new();
    // The key of the top-level entry whose value comes next, once read.
    let mut key: Option<String> = None;
    let mut collection: Option<TopCollection> = None;
    // The values each anchor names: a scalar's value, or the values of the
    // scalars directly in a list. An anchor on a mapping names none.
    let mut anchors: HashMap<usize, Vec<String>> = HashMap::new();
    let mut found = Vec::new();

    for event in Parser::new_from_str(adjusted) {
        let (event, span) = event.map_err(|err| {
            let at = err.marker().byte_offset();
            FrontmatterError::new(
                err.to_string(),
                at.map(|at| position_at(text.original, text.original_offset(at))),
            )
        })?;
        let place = match (span.start.byte_offset(), span.end.byte_offset()) {
            (Some(start), Some(end)) => {
                Some(text.original_offset(start)..text.original_offset(end))
            }
            _ => None,
        };
        let depth = open.len();
        match event {
            Event::MappingStart(_, anchor, _) | Event::SequenceStart(_, anchor, _)
                if depth == 0 =>
            {
                if !matches!(event, Event::MappingStart(..)) {
                    return Ok(Vec::new());
                }
                open.push(OpenCollection {
                    anchor,
                    items: None,
                });
            }
            Event::Scalar(..) | Event::Alias(_) if depth == 0 => return Ok(Vec::new()),
            Event::Scalar(value, style, anchor, tag) => {
                let value = value.to_string();
                if anchor != 0 {
                    anchors.insert(anchor, vec![value.clone()]);
                }
                if let Some(items) = open.last_mut().and_then(|open| open.items.as_mut()) {
                    items.push(value.clone());
                }
                let (field, list_anchored) = match depth {
                    1 => match key.take() {
                        None => {
                            key = Some(value);
                            continue;
                        }
                        Some(field) => (field, false),
                    },
                    2 => match &collection {
                        Some(TopCollection {
                            is_key: false,
                            list_of: Some(field),
                            anchored,
                        }) => (field.clone(), *anchored),
                        _ => continue,
                    },
                    _ => continue,
                };
                if !fields.contains(&field.as_str()) || reads_as_null(&value, style, tag.as_deref())
                {
                    continue;
                }
                let Some(at) = place else {
                    continue;
                };
                let source = &text.original[at.clone()];
                let style = match style {
                    ScalarStyle::Literal | ScalarStyle::Folded => ReferenceStyle::Block,
                    _ if source.starts_with('\'') => ReferenceStyle::SingleQuoted,
                    _ if source.starts_with('"') => ReferenceStyle::DoubleQuoted,
                    _ => ReferenceStyle::Plain,
                };
                found.push(ReferenceScalar {
                    field,
                    value,
                    at,
                    style,
                    shared: (list_anchored || anchor != 0).then_some(Sharing::Anchored),
                });
            }
            Event::Alias(id) => {
                let values = anchors.get(&id).cloned();
                if let Some(items) = open.last_mut().and_then(|open| open.items.as_mut()) {
                    items.extend(values.iter().flatten().cloned());
                }
                let field = match depth {
                    1 => match key.take() {
                        // An aliased key reads as no field.
                        None => {
                            key = Some(String::new());
                            continue;
                        }
                        Some(field) => field,
                    },
                    2 => match &collection {
                        Some(TopCollection {
                            is_key: false,
                            list_of: Some(field),
                            ..
                        }) => field.clone(),
                        _ => continue,
                    },
                    _ => continue,
                };
                if !fields.contains(&field.as_str()) {
                    continue;
                }
                let Some(at) = place else {
                    continue;
                };
                let values = values.unwrap_or_else(|| vec![text.original[at.clone()].to_string()]);
                for value in values {
                    found.push(ReferenceScalar {
                        field: field.clone(),
                        value,
                        at: at.clone(),
                        style: ReferenceStyle::Plain,
                        shared: Some(Sharing::Alias),
                    });
                }
            }
            Event::MappingStart(_, anchor, _) | Event::SequenceStart(_, anchor, _) => {
                let is_list = matches!(event, Event::SequenceStart(..));
                if depth == 1 {
                    let is_key = key.is_none();
                    let list_of = match (is_list, key.take()) {
                        (true, Some(field)) => Some(field),
                        _ => None,
                    };
                    collection = Some(TopCollection {
                        is_key,
                        list_of,
                        anchored: anchor != 0,
                    });
                }
                open.push(OpenCollection {
                    anchor,
                    items: is_list.then(Vec::new),
                });
            }
            Event::MappingEnd | Event::SequenceEnd => {
                if let Some(closed) = open.pop()
                    && closed.anchor != 0
                    && let Some(items) = closed.items
                {
                    anchors.insert(closed.anchor, items);
                }
                if open.len() == 1
                    && let Some(closed) = collection.take()
                    && closed.is_key
                {
                    key = Some(String::new());
                }
            }
            _ => {}
        }
    }
    Ok(found)
}

/// One scalar of a frontmatter, at any depth, as [`scalars`] finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scalar {
    /// Where the scalar sits: the keys and list indexes leading to it from
    /// the top-level mapping.
    pub(crate) path: FieldPath,
    /// The scalar's value, as the typed reader reads it.
    pub(crate) value: String,
}

/// What the key of a mapping entry being walked by [`scalars`] is, once
/// read.
enum MapKey {
    /// No key read yet: the next node is a key.
    Expected,
    /// A scalar key: the next node is its value.
    Named(String),
    /// A key that is a collection, or an alias of one: its value is
    /// passed over.
    Unusable,
}

/// A collection open while [`scalars`] walks the text.
enum Frame {
    /// A mapping, and the state of its current entry.
    Map(MapKey),
    /// A list, and the index of its next item.
    Seq(usize),
}

/// Where the next node [`scalars`] reads sits.
enum Slot {
    /// It is the whole frontmatter.
    Root,
    /// It is a mapping key.
    Key,
    /// It is a value at this last path segment, or a value that is passed
    /// over (`None`).
    Value(Option<PathSegment>),
}

/// The [`Slot`] of the next node in the innermost of `frames`, advancing
/// that collection past it.
fn next_slot(frames: &mut [Frame]) -> Slot {
    match frames.last_mut() {
        None => Slot::Root,
        Some(Frame::Seq(next)) => {
            let index = *next;
            *next += 1;
            Slot::Value(Some(PathSegment::Index(index)))
        }
        Some(Frame::Map(key)) => match std::mem::replace(key, MapKey::Expected) {
            MapKey::Expected => Slot::Key,
            MapKey::Named(name) => Slot::Value(Some(PathSegment::Key(name))),
            MapKey::Unusable => Slot::Value(None),
        },
    }
}

/// Every scalar of `text`, the YAML between a document's `---` delimiters,
/// at any depth, in file order, each with its [`FieldPath`]: a mapping key
/// is a [`PathSegment::Key`] and a list item a [`PathSegment::Index`].
///
/// `text` is read through the same adjustments and parser events as the
/// typed reader, so a value reads exactly as it does there.
///
/// Passed over:
///
/// - a scalar that reads as null (see [`reads_as_null`]): it holds nothing;
/// - an entry whose key is a collection, or an alias of one: both that key
///   and its value;
/// - an alias of a collection. An alias of an anchored scalar yields the
///   anchor's value at the alias's path.
///
/// A frontmatter that is not a mapping has no scalars.
///
/// # Errors
///
/// Returns a [`FrontmatterError`] if `text` is not YAML.
pub(crate) fn scalars(text: &str) -> Result<Vec<Scalar>, FrontmatterError> {
    let text = adjusted(text);
    let mut frames: Vec<Frame> = Vec::new();
    let mut path: Vec<PathSegment> = Vec::new();
    // Collections open inside a node being passed over.
    let mut skipped = 0usize;
    // The value each anchored, non-null scalar holds.
    let mut anchors: HashMap<usize, String> = HashMap::new();
    let mut found = Vec::new();
    let mut push = |path: &[PathSegment], segment: PathSegment, value: String| {
        let mut at = path.to_vec();
        at.push(segment);
        found.push(Scalar {
            path: FieldPath::new(at),
            value,
        });
    };

    for event in Parser::new_from_str(text.as_str()) {
        let (event, _span) = event.map_err(|err| {
            let at = err.marker().byte_offset();
            FrontmatterError::new(
                err.to_string(),
                at.map(|at| position_at(text.original, text.original_offset(at))),
            )
        })?;
        match event {
            Event::Scalar(value, style, anchor, tag) => {
                let value = value.to_string();
                let null = reads_as_null(&value, style, tag.as_deref());
                if anchor != 0 && !null {
                    anchors.insert(anchor, value.clone());
                }
                if skipped > 0 {
                    continue;
                }
                match next_slot(&mut frames) {
                    Slot::Key => {
                        if let Some(Frame::Map(key)) = frames.last_mut() {
                            *key = MapKey::Named(value);
                        }
                    }
                    Slot::Value(Some(segment)) if !null => push(&path, segment, value),
                    Slot::Root | Slot::Value(_) => {}
                }
            }
            Event::Alias(id) => {
                if skipped > 0 {
                    continue;
                }
                let value = anchors.get(&id).cloned();
                match next_slot(&mut frames) {
                    Slot::Key => {
                        if let Some(Frame::Map(key)) = frames.last_mut() {
                            *key = value.map_or(MapKey::Unusable, MapKey::Named);
                        }
                    }
                    Slot::Value(Some(segment)) => {
                        if let Some(value) = value {
                            push(&path, segment, value);
                        }
                    }
                    Slot::Root | Slot::Value(None) => {}
                }
            }
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                if skipped > 0 {
                    skipped += 1;
                    continue;
                }
                let frame = if matches!(event, Event::MappingStart(..)) {
                    Frame::Map(MapKey::Expected)
                } else {
                    Frame::Seq(0)
                };
                match next_slot(&mut frames) {
                    Slot::Root => {
                        if matches!(frame, Frame::Seq(_)) {
                            return Ok(Vec::new());
                        }
                        frames.push(frame);
                    }
                    Slot::Key => {
                        if let Some(Frame::Map(key)) = frames.last_mut() {
                            *key = MapKey::Unusable;
                        }
                        skipped = 1;
                    }
                    Slot::Value(None) => skipped = 1,
                    Slot::Value(Some(segment)) => {
                        path.push(segment);
                        frames.push(frame);
                    }
                }
            }
            Event::MappingEnd | Event::SequenceEnd => {
                if skipped > 0 {
                    skipped -= 1;
                    continue;
                }
                frames.pop();
                // The top-level mapping sits at no path segment.
                if !frames.is_empty() {
                    path.pop();
                }
            }
            _ => {}
        }
    }
    Ok(found)
}

/// The keys serde-derive reads for `T`, a plain struct: the field list it
/// hands the deserializer.
///
/// Returns an empty list for a type that is not such a struct — one that
/// flattens a field, say, which serde reads as a map with no field list.
pub(crate) fn struct_fields<T: DeserializeOwned>() -> &'static [&'static str] {
    let fields = Cell::new(None);
    let _ = T::deserialize(FieldProbe(&fields));
    fields.get().unwrap_or_default()
}

/// A deserializer that reads nothing: asked for a struct, it notes the
/// struct's field list and stops.
struct FieldProbe<'a>(&'a Cell<Option<&'static [&'static str]>>);

/// Why a [`FieldProbe`] stopped. It always does.
#[derive(Debug)]
struct ProbeStopped;

impl fmt::Display for ProbeStopped {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("probe stopped")
    }
}

impl std::error::Error for ProbeStopped {}

impl serde::de::Error for ProbeStopped {
    fn custom<M: fmt::Display>(_: M) -> Self {
        ProbeStopped
    }
}

impl<'de> Deserializer<'de> for FieldProbe<'_> {
    type Error = ProbeStopped;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, ProbeStopped> {
        Err(ProbeStopped)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, ProbeStopped> {
        self.0.set(Some(fields));
        Err(ProbeStopped)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map enum identifier ignored_any
    }
}

/// The writer options under which frontmatter is laid out as close to what
/// `serde_yaml` wrote as the serializer gets. Each differs from the
/// library's default.
fn writer_options() -> SerializerOptions {
    serde_saphyr::ser_options! {
        // Dates, timestamps and `yes`/`no` are written bare, as they always
        // were, and not quoted for the benefit of a YAML 1.1 reader. The
        // reader takes them for text either way.
        yaml_12: true,
        // No `%YAML 1.2` and `---` at the top, which `yaml_12` turns on: the
        // `---` would be taken for the document's closing delimiter.
        no_lang_directive: true,
        // A long single-line string stays on the line of its key and is not
        // folded over several as `>-`.
        folded_wrap_chars: usize::MAX,
    }
}

/// One change an adjustment makes to the text it is given: the bytes at
/// `at` give way to `with`.
struct Replacement {
    at: Range<usize>,
    with: String,
}

/// A [`Replacement`] once applied: `removed` bytes at `at`, an offset in
/// the text before the change, became `inserted` bytes.
struct Edit {
    at: usize,
    removed: usize,
    inserted: usize,
}

/// The text the reader is handed, with the changes that made it out of the
/// original, so a place in it can be traced back.
struct Rewritten<'a> {
    original: &'a str,
    text: Cow<'a, str>,
    /// The edits of each adjustment that changed something, in the order
    /// they ran. An adjustment works on the text the one before it left, so
    /// its offsets index that text, not the original.
    passes: Vec<Vec<Edit>>,
}

impl<'a> Rewritten<'a> {
    fn new(original: &'a str) -> Self {
        Rewritten {
            original,
            text: Cow::Borrowed(original),
            passes: Vec::new(),
        }
    }

    /// The text as it stands.
    fn as_str(&self) -> &str {
        &self.text
    }

    /// Makes one adjustment's `replacements`, which are in the order they
    /// occur in the text as it stands and do not overlap. The text is
    /// copied once however many there are, and not at all when there are
    /// none.
    fn apply(&mut self, replacements: impl IntoIterator<Item = Replacement>) {
        let mut text = String::new();
        let mut edits = Vec::new();
        let mut copied = 0;
        for Replacement { at, with } in replacements {
            text.push_str(&self.text[copied..at.start]);
            text.push_str(&with);
            copied = at.end;
            edits.push(Edit {
                at: at.start,
                removed: at.len(),
                inserted: with.len(),
            });
        }
        if edits.is_empty() {
            return;
        }
        text.push_str(&self.text[copied..]);
        self.text = Cow::Owned(text);
        self.passes.push(edits);
    }

    /// The byte offset in the original of `at`, a byte offset in the text
    /// as it stands. A place inside a replacement is where the text it
    /// replaced began.
    fn original_offset(&self, at: usize) -> usize {
        self.passes.iter().rev().fold(at, |at, edits| {
            // How far the text before this pass and the text after it have
            // each been accounted for.
            let (mut before, mut after) = (0, 0);
            for edit in edits {
                let replacement = after + (edit.at - before);
                if at < replacement {
                    break;
                }
                if at < replacement + edit.inserted {
                    return edit.at;
                }
                before = edit.at + edit.removed;
                after = replacement + edit.inserted;
            }
            before + (at - after)
        })
    }

    /// The 1-based line and column in the original of `location`, a place
    /// the reader found in the text as it stands.
    ///
    /// A text no adjustment changed keeps the reader's own count. Otherwise
    /// the place is traced back through the edits and counted again in the
    /// original, the way the reader counts.
    fn original_position(&self, location: &Location) -> (u64, u64) {
        let span = location.span();
        if self.passes.is_empty() || span == Span::UNKNOWN {
            return (location.line(), location.column());
        }
        // The reader states every place as a count of characters, and only
        // some as a count of bytes: a syntax error has none.
        let at = usize::try_from(span.offset())
            .ok()
            .and_then(|characters| self.text.char_indices().nth(characters))
            .map_or(self.text.len(), |(at, _)| at);
        position_at(self.original, self.original_offset(at))
    }
}

/// The 1-based line and column of the byte offset `at` in `text`, counted
/// as the reader counts them: a line ends at a line feed, a carriage return
/// or the pair of them, and every character on it is one column, whatever
/// its width in bytes — a tab and a U+2028 included, a byte order mark that
/// opens the line excepted.
fn position_at(text: &str, at: usize) -> (u64, u64) {
    let (mut line, mut column) = (1, 1);
    let mut after_carriage_return = false;
    for (_, ch) in text.char_indices().take_while(|&(start, _)| start < at) {
        match ch {
            // The second half of a CRLF, which has already ended the line.
            '\n' if after_carriage_return => {}
            '\n' | '\r' => (line, column) = (line + 1, 1),
            '\u{feff}' if column == 1 => {}
            _ => column += 1,
        }
        after_carriage_return = ch == '\r';
    }
    (line, column)
}

/// The reader options under which a file `serde_yaml` wrote, or accepted,
/// reads the way it did.
///
/// All but the last differ from the library's defaults. They matter where
/// serde buffers a value before it knows the target type — an internally
/// tagged enum (`ReviewTarget`), a flattened struct (`Run`), an anchor — and
/// the reader has to guess what a bare scalar is.
fn options() -> Options {
    serde_saphyr::options! {
        // `yes`, `no`, `on`, `off`, `y` and `n` are strings; the old writer
        // left them unquoted.
        strict_booleans: true,
        // So are `0755` and `1_000`.
        leading_zero_numbers_as_strings: true,
        underscored_numbers_as_strings: true,
        // A repeated unknown key is ignored, and a repeated known field is
        // serde's to reject, as before.
        duplicate_keys: DuplicateKeyPolicy::PassThrough,
        // `<<` is an ordinary (unknown, so ignored) key, not a merge.
        merge_keys: MergeKeyPolicy::AsOrdinary,
        // A `!!binary` string is its text, not its base64 decoding.
        ignore_binary_tag_for_string: true,
        // One-line messages: rdm reports the position itself.
        with_snippet: false,
        // The default, stated because `quote_scalars_read_differently`
        // tells a number that is not finite by the error it produces.
        non_finite_float_policy: NonFiniteFloatPolicy::Reject,
    }
}

/// Reads U+2028 and U+2029 as line breaks.
///
/// YAML 1.1 counted them as line breaks and YAML 1.2 does not, so the old
/// writer laid a string containing one out across two lines. Read as an
/// ordinary character, the continuation line's indentation leaks into the
/// string, or the scalar swallows the key that follows it. Turning each into
/// a newline gives the reader the line structure the writer produced, so
/// the document loads with every key intact. The separator itself reads
/// back as a line break — a newline in a block scalar, a space in a quoted
/// one — rather than as the character that was written.
fn line_separators_as_breaks(text: &str) -> Vec<Replacement> {
    const SEPARATORS: [char; 2] = ['\u{2028}', '\u{2029}'];
    text.match_indices(SEPARATORS)
        .map(|(at, separator)| Replacement {
            at: at..at + separator.len(),
            with: "\n".to_string(),
        })
        .collect()
}

/// Where a block scalar that is the last value in a text lies in it.
struct LastBlockScalar {
    /// The byte offset its content starts at.
    content_start: usize,
    /// The byte offset it ends at.
    end: usize,
    /// The byte offset the node before it ends at, or 0 when it is the
    /// first.
    previous_end: usize,
}

/// Finds the last value in `text` when it is a block scalar whose value
/// ends in a line break, or `None` when the last value is anything else or
/// `text` does not parse.
///
/// The reader and the writer both ask this. To the reader such a scalar may
/// have run into the end of the text ([`strip_unterminated_block_scalar`]);
/// the writer, having written one, leaves an empty line after it
/// ([`write_entries`]).
fn last_block_scalar_kept_break(text: &str) -> Option<LastBlockScalar> {
    // Cheap pre-filter: a block scalar has an indicator.
    if !text.contains(['|', '>']) {
        return None;
    }
    let mut last_scalar = None;
    let mut previous_end = 0;
    for event in Parser::new_from_str(text) {
        let (event, span) = event.ok()?;
        let (start, end) = (span.start.byte_offset()?, span.end.byte_offset()?);
        match event {
            Event::Scalar(value, style, ..) => {
                let block = matches!(style, ScalarStyle::Literal | ScalarStyle::Folded);
                last_scalar = (block && value.ends_with('\n')).then_some(LastBlockScalar {
                    content_start: start,
                    end,
                    previous_end,
                });
                previous_end = end;
            }
            // Closing events follow the last node without being one.
            Event::StreamStart
            | Event::StreamEnd
            | Event::DocumentStart(..)
            | Event::DocumentEnd
            | Event::MappingEnd
            | Event::SequenceEnd => {}
            _ => {
                last_scalar = None;
                previous_end = end;
            }
        }
    }
    last_scalar
}

/// Rewrites a block scalar that runs into the end of `text` so it ends
/// without a line break, returning the change to its header, or `None`
/// when `text` has no such scalar.
///
/// Frontmatter reaches the reader without the line break before the closing
/// `---`. When the last thing in it is a block scalar (`body: |`), the old
/// reader found no final line break to keep and returned the text without
/// one; `serde-saphyr` supplies one. That last scalar is real data — the
/// body or reply of a review's last comment — so the header's chomping
/// indicator is replaced with `-` (strip), which says what the old reader
/// did.
fn strip_unterminated_block_scalar(text: &str) -> Option<Replacement> {
    // Cheap pre-filter: only a text that stops in the middle of an indented
    // line can be affected. A text that ends with a line break — a file
    // with CRLF line endings still carries the `\r` — has the break and
    // keeps it.
    let last_line = text.rsplit(['\n', '\r']).next().unwrap_or(text);
    if !last_line.starts_with([' ', '\t']) {
        return None;
    }

    // The last node must be a block scalar that ends at the end of the text
    // with a line break the text does not have.
    let LastBlockScalar {
        content_start,
        end,
        previous_end,
    } = last_block_scalar_kept_break(text)?;
    if end != text.len() {
        return None;
    }

    // The last line is content only where it reaches past the scalar's
    // indentation, which is the column the content starts at. Spaces that
    // stop short of it are an empty line: the break before them is in the
    // text and stays. Past it, anything is content — a tab, further spaces,
    // a space that is not ASCII — as YAML counts only the space as
    // indentation.
    let content_line = text[..content_start].rfind(['\n', '\r'])? + 1;
    if last_line.len() <= content_start - content_line {
        return None;
    }

    // The header is the nearest non-blank line above the scalar's content.
    // Blank is as YAML has it, spaces and tabs, with the `\r` a CRLF line
    // ending leaves behind.
    let mut header_end = text[..content_start].rfind('\n')?;
    let header_start = loop {
        let start = text[..header_end].rfind('\n').map_or(0, |at| at + 1);
        let line = &text[start..header_end];
        if start == 0 || !line.trim_matches([' ', '\t', '\r']).is_empty() {
            break start;
        }
        header_end = start - 1;
    };
    // Look only past the node before it (the key, say), which may itself
    // contain a `|` or `>`.
    let from = header_start.max(previous_end.min(header_end));
    let header = &text[from..header_end];

    // The indicator is the `|` or `>` followed by nothing but an indentation
    // digit, a chomping sign, blanks and a comment.
    header.char_indices().find_map(|(at, ch)| {
        if ch != '|' && ch != '>' {
            return None;
        }
        let rest = &header[at + 1..];
        let signs = rest
            .chars()
            .take_while(|c| matches!(c, '+' | '-' | '1'..='9'))
            .count();
        let (signs, tail) = rest.split_at(signs);
        let ends_the_line = tail.trim().is_empty()
            || (tail.starts_with([' ', '\t']) && tail.trim_start().starts_with('#'));
        if signs.len() > 2 || !ends_the_line {
            return None;
        }
        let indentation: String = signs.chars().filter(char::is_ascii_digit).collect();
        let signs_at = from + at + 1;
        Some(Replacement {
            at: signs_at..signs_at + signs.len(),
            with: format!("{indentation}-"),
        })
    })
}

/// Quotes each bare scalar that has to reach rdm as its text and that the
/// reader, where it guesses the type, would not read as text, returning
/// one replacement for each, in the order they occur in `text`.
///
/// There are two kinds. The first is a string the reader takes for a
/// number. Where it had to guess, the old reader called a bare scalar a
/// number only if it spelled one its own way, and the old writer quoted a
/// string only when that reader would have misread it. The reader knows
/// more spellings: a radix prefix in capitals (`0X1F`, `-0O17`, `+0B101`), a
/// signed `.nan`, and a decimal float too large to hold (`1e999`, or a
/// commit id made of digits and a single `e`). Read as a number, such a
/// string fails to load where a string is expected and silently becomes a
/// number where anything is.
///
/// The second is a number that is not finite — `.inf`, `.nan` — which the
/// old reader took for a number too. Where the type is guessed the reader
/// refuses it, and none of its policies returns the text as written.
/// Quoted, it reads as that text there, and still as the number where a
/// float is asked for.
///
/// The two readers are asked rather than the spellings listed:
/// [`old_reader_read_a_number`] restates the old reader's rule, and
/// [`GuessedString`] puts the scalar to the reader itself. Only a scalar
/// that starts the way a number does — with a digit, a sign or a dot — is
/// asked about; over every other bare scalar the two agree under
/// [`options`]. Quoting a scalar the old reader read as a string never
/// changes what it holds.
///
/// Every such scalar is found in this one walk, so the text is read once
/// however many there are.
fn quote_scalars_read_differently(text: &str) -> Vec<Replacement> {
    // Each replacement, and whether the reader refuses the scalar.
    let mut quoted = Vec::new();
    for event in Parser::new_from_str(text) {
        // A text that does not parse is the reader's to report, as it was
        // written — but for the scalars it refuses. It reads as it goes, so
        // it would stop at one of those before it got to the problem.
        let Ok((event, span)) = event else {
            quoted.retain(|&(_, refused)| refused);
            break;
        };
        // A tag states the type, so nothing is guessed.
        let Event::Scalar(value, ScalarStyle::Plain, _, None) = event else {
            continue;
        };
        if !value.starts_with(|first| matches!(first, '0'..='9' | '+' | '-' | '.')) {
            continue;
        }
        // To the reader it is a string already, as it was to the old one.
        let Err(guess) = serde_saphyr::from_str_with_options::<GuessedString>(&value, options())
        else {
            continue;
        };
        // A number the reader refuses for not being finite is quoted
        // whatever the old reader made of it. Any other is left bare when
        // it was a number to the old reader too.
        let refused = matches!(
            guess.without_snippet(),
            serde_saphyr::Error::NonFiniteFloat { .. }
        );
        if !refused && old_reader_read_a_number(&value) {
            continue;
        }
        let (Some(start), Some(end)) = (span.start.byte_offset(), span.end.byte_offset()) else {
            continue;
        };
        // A scalar folded over several lines is not its own source text; its
        // value has a space in it, which no number does.
        if text.get(start..end) != Some(&*value) {
            continue;
        }
        let replacement = Replacement {
            at: start..end,
            with: format!("'{}'", value.replace('\'', "''")),
        };
        quoted.push((replacement, refused));
    }
    quoted
        .into_iter()
        .map(|(replacement, _)| replacement)
        .collect()
}

/// Whether the old reader, `serde_yaml` 0.9, read the bare scalar `scalar`
/// as an integer or a float where it had to guess a type.
///
/// Its rule, restated. After at most one sign, a number is one of: `0x`,
/// `0o` or `0b` — in lower case only — and digits of that radix that fit in
/// 128 bits; `.inf`, or unsigned `.nan`, in one of three casings; or what
/// Rust parses to a finite `f64`, which covers every decimal integer it
/// took, unless it is all digits behind a redundant leading zero (`0755`).
fn old_reader_read_a_number(scalar: &str) -> bool {
    let (negative, unsigned) = match scalar.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, scalar.strip_prefix('+').unwrap_or(scalar)),
    };
    // Rust's own parsers accept a sign, which here would be a second one.
    let signed_twice = unsigned.starts_with(['+', '-']);
    let leading_zero = unsigned.len() > 1
        && unsigned.starts_with('0')
        && unsigned.bytes().all(|digit| digit.is_ascii_digit());

    let prefixed = [("0x", 16), ("0o", 8), ("0b", 2)]
        .into_iter()
        .find_map(|(prefix, radix)| Some((unsigned.strip_prefix(prefix)?, radix)))
        .is_some_and(|(digits, radix)| {
            !digits.starts_with(['+', '-'])
                && if negative {
                    i128::from_str_radix(&format!("-{digits}"), radix).is_ok()
                } else {
                    u128::from_str_radix(digits, radix).is_ok()
                }
        });
    let non_finite =
        matches!(unsigned, ".inf" | ".Inf" | ".INF") || matches!(scalar, ".nan" | ".NaN" | ".NAN");
    let decimal =
        !signed_twice && !leading_zero && unsigned.parse::<f64>().is_ok_and(f64::is_finite);

    prefixed || non_finite || decimal
}

/// Reads a bare scalar the way the reader does where it has to guess a
/// type, and succeeds only when the guess is a string.
struct GuessedString;

impl<'de> Deserialize<'de> for GuessedString {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct StringOnly;

        impl Visitor<'_> for StringOnly {
            type Value = GuessedString;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a string")
            }

            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                Ok(GuessedString)
            }
        }

        deserializer.deserialize_any(StringOnly)
    }
}

/// Words a reader failure for someone editing a plan file: the library's
/// user-facing message, with the position left out of the text because
/// [`FrontmatterError`] carries it.
struct ProblemText;

impl Localizer for ProblemText {
    fn attach_location<'a>(&self, base: Cow<'a, str>, _: Location) -> Cow<'a, str> {
        base
    }

    fn alias_defined_at(&self, _: Location) -> String {
        String::new()
    }

    fn alias_used_at(&self, _: Location) -> String {
        String::new()
    }
}

impl MessageFormatter for ProblemText {
    fn localizer(&self) -> &dyn Localizer {
        self
    }

    fn format_message<'a>(&self, err: &'a serde_saphyr::Error) -> Cow<'a, str> {
        UserMessageFormatter.format_message(err)
    }
}

/// Converts the reader's error over `text` into rdm-core's own, placed in
/// the original of `text`.
fn describe(err: &serde_saphyr::Error, text: &Rewritten<'_>) -> FrontmatterError {
    let problem = err.render_with_options(serde_saphyr::render_options! {
        formatter: &ProblemText,
        snippets: SnippetMode::Off,
    });
    let position = err
        .location()
        .map(|location| text.original_position(&location));
    FrontmatterError::new(problem, position)
}

#[cfg(test)]
mod tests {
    use crate::item_ref::ItemRef;
    use serde_json::{Value, json};

    use super::*;
    use crate::model::{Anchor, Phase, PhaseStatus, ReviewTarget, Run, RunTarget, Task};

    /// Scalars the old writer left bare and the old reader gave back as
    /// strings, though a YAML 1.1 reader takes them for booleans or numbers
    /// and a YAML 1.2 one for numbers too: a radix prefix in capitals under
    /// each sign, a signed `.nan` in each casing, and a float too large to
    /// hold under each sign and exponent letter.
    const BARE_WORDS: [&str; 38] = [
        "yes", "Yes", "no", "on", "off", "y", "n", "Y", "N", "0755", "-007", "1_000", "0xFF_FF",
        "0X1F", "0XFF", "0Xff", "0X0", "+0X1F", "-0X1F", "0O17", "0O0", "+0O17", "-0O17", "0B101",
        "0B0", "+0B101", "-0B101", "+.nan", "-.nan", "+.NaN", "-.NaN", "+.NAN", "-.NAN", "1e999",
        "1E999", "+1e999", "-1e309", "1.5e999",
    ];

    fn task_titled(title_yaml: &str) -> String {
        format!(
            "project: p\ntitle: {title_yaml}\nstatus: open\npriority: high\ncreated: 2026-03-14\n"
        )
    }

    fn run_yaml(id: &str, target: &str, args: &str) -> String {
        format!(
            "id: {id}\nproject: rdm\ndriver: autopilot\nroadmap: {target}\nargs: {args}\n\
             status: open\nstarted: 2026-09-24T15:30:12.345Z\nstop_reason: {args}\nunits: []\n"
        )
    }

    // -- every scalar, with its path --

    /// Each scalar `scalars` finds in `yaml`, as `(path, value)`.
    fn every_scalar(yaml: &str) -> Vec<(String, String)> {
        scalars(yaml)
            .unwrap()
            .into_iter()
            .map(|scalar| (scalar.path.to_string(), scalar.value))
            .collect()
    }

    fn at(path: &str, value: &str) -> (String, String) {
        (path.to_string(), value.to_string())
    }

    #[test]
    fn scalars_reads_nested_mapping_and_list_paths_in_file_order() {
        let yaml = "title: t\nmeta:\n  owner: x\n  ids: [1, 2]\nnotes:\n- n: 3\n  text: hi\n- n: 7\n  see:\n    deep: d\n";
        assert_eq!(
            every_scalar(yaml),
            vec![
                at("title", "t"),
                at("meta.owner", "x"),
                at("meta.ids[0]", "1"),
                at("meta.ids[1]", "2"),
                at("notes[0].n", "3"),
                at("notes[0].text", "hi"),
                at("notes[1].n", "7"),
                at("notes[1].see.deep", "d"),
            ]
        );
        let paths = scalars(yaml).unwrap();
        assert_eq!(
            paths[7].path.segments(),
            &[
                PathSegment::Key("notes".to_string()),
                PathSegment::Index(1),
                PathSegment::Key("see".to_string()),
                PathSegment::Key("deep".to_string()),
            ]
        );
    }

    #[test]
    fn scalars_passes_over_a_scalar_that_reads_as_null() {
        let yaml = "a: ~\nb:\nc: null\nd: '~'\ne: [x, ~]\nf: !!null x\n";
        assert_eq!(every_scalar(yaml), vec![at("d", "~"), at("e[0]", "x")]);
    }

    #[test]
    fn scalars_decodes_block_and_quoted_scalars() {
        let yaml = "lit: |\n  one\n  two\nfold: >-\n  a\n  b\nsq: 'it''s'\ndq: \"x\\ty\"\n";
        assert_eq!(
            every_scalar(yaml),
            vec![
                at("lit", "one\ntwo\n"),
                at("fold", "a b"),
                at("sq", "it's"),
                at("dq", "x\ty"),
            ]
        );
    }

    #[test]
    fn scalars_reads_an_alias_of_a_scalar_at_the_alias_and_none_of_a_collection() {
        let yaml =
            "a: &v rdm:task/t\nb: *v\nc: [*v]\nlist: &l [x]\ncopy: *l\nmap: &m {k: y}\nalso: *m\n";
        assert_eq!(
            every_scalar(yaml),
            vec![
                at("a", "rdm:task/t"),
                at("b", "rdm:task/t"),
                at("c[0]", "rdm:task/t"),
                at("list[0]", "x"),
                at("map.k", "y"),
            ]
        );
    }

    #[test]
    fn scalars_passes_over_an_entry_whose_key_is_a_collection() {
        let yaml = "? [a, b]\n: skipped\nkept: k\n? {x: 1}\n: {y: 2}\nlast: l\n";
        assert_eq!(every_scalar(yaml), vec![at("kept", "k"), at("last", "l")]);
    }

    #[test]
    fn scalars_of_a_frontmatter_that_is_not_a_mapping_are_none() {
        assert_eq!(every_scalar("- a\n- b\n"), Vec::<(String, String)>::new());
        assert_eq!(every_scalar("just words\n"), Vec::<(String, String)>::new());
        assert!(scalars("a: [unclosed\n").is_err());
    }

    // -- reference scalars --

    /// One scalar as [`references`] reports it: (field, value, source text,
    /// style, shared).
    type Found = (String, String, String, ReferenceStyle, Option<Sharing>);

    /// Each scalar `reference_scalars` finds in `yaml` for `fields`.
    fn references(yaml: &str, fields: &[&str]) -> Vec<Found> {
        reference_scalars(yaml, fields)
            .unwrap()
            .into_iter()
            .map(|found| {
                (
                    found.field,
                    found.value,
                    yaml[found.at].to_string(),
                    found.style,
                    found.shared,
                )
            })
            .collect()
    }

    fn plain(field: &str, value: &str) -> Found {
        (
            field.into(),
            value.into(),
            value.into(),
            ReferenceStyle::Plain,
            None,
        )
    }

    #[test]
    fn reference_scalars_finds_each_item_of_a_block_list() {
        let yaml = "title: t\nphases:\n- a\n- b\ntags:\n- a\n";
        assert_eq!(
            references(yaml, &["phases"]),
            vec![plain("phases", "a"), plain("phases", "b")]
        );
    }

    #[test]
    fn reference_scalars_finds_each_item_of_a_flow_list() {
        let yaml = "dependencies: [beta, 'gamma', \"delta\"]\n";
        assert_eq!(
            references(yaml, &["dependencies"]),
            vec![
                plain("dependencies", "beta"),
                (
                    "dependencies".into(),
                    "gamma".into(),
                    "'gamma'".into(),
                    ReferenceStyle::SingleQuoted,
                    None
                ),
                (
                    "dependencies".into(),
                    "delta".into(),
                    "\"delta\"".into(),
                    ReferenceStyle::DoubleQuoted,
                    None
                ),
            ]
        );
    }

    #[test]
    fn reference_scalars_finds_a_scalar_field() {
        let yaml = "plan: p\nimplements: phase/r/phase-1-a\nsupersedes: 'plan/q'\n";
        assert_eq!(
            references(yaml, &["implements", "supersedes"]),
            vec![
                plain("implements", "phase/r/phase-1-a"),
                (
                    "supersedes".into(),
                    "plan/q".into(),
                    "'plan/q'".into(),
                    ReferenceStyle::SingleQuoted,
                    None
                ),
            ]
        );
    }

    #[test]
    fn reference_scalars_flags_anchors_and_aliases_and_reads_tags_and_block_scalars() {
        let yaml = "phases:\n- &first a\n- !!str b\n- *first\n- |-\n  c\n- [d]\n- e\n- !!str 'f'\n";
        assert_eq!(
            references(yaml, &["phases"]),
            vec![
                (
                    "phases".into(),
                    "a".into(),
                    "a".into(),
                    ReferenceStyle::Plain,
                    Some(Sharing::Anchored)
                ),
                // A tag is not part of the scalar's place, so respelling the
                // scalar keeps it.
                plain("phases", "b"),
                // An alias reads as the value its anchor names.
                (
                    "phases".into(),
                    "a".into(),
                    "*first".into(),
                    ReferenceStyle::Plain,
                    Some(Sharing::Alias)
                ),
                (
                    "phases".into(),
                    "c".into(),
                    "c\n".into(),
                    ReferenceStyle::Block,
                    None
                ),
                plain("phases", "e"),
                (
                    "phases".into(),
                    "f".into(),
                    "'f'".into(),
                    ReferenceStyle::SingleQuoted,
                    None
                ),
            ]
        );
    }

    #[test]
    fn reference_scalars_flags_every_item_of_an_anchored_list_and_each_alias_of_it() {
        // Respelling `phases` in place would change `x_mirror` and
        // `dependencies` through the aliases, so every item is anchored and
        // the aliased field is reported as the alias it is.
        let yaml = "phases: &ps\n- phase-1-a\n- phase-2-b\nx_mirror: *ps\ndependencies: *ps\n";
        let shared = |value: &str, source: &str, sharing| -> Found {
            (
                if sharing == Sharing::Anchored {
                    "phases"
                } else {
                    "dependencies"
                }
                .into(),
                value.into(),
                source.into(),
                ReferenceStyle::Plain,
                Some(sharing),
            )
        };
        assert_eq!(
            references(yaml, &["phases", "dependencies"]),
            vec![
                shared("phase-1-a", "phase-1-a", Sharing::Anchored),
                shared("phase-2-b", "phase-2-b", Sharing::Anchored),
                shared("phase-1-a", "*ps", Sharing::Alias),
                shared("phase-2-b", "*ps", Sharing::Alias),
            ]
        );
    }

    #[test]
    fn reference_scalars_reads_a_field_aliasing_a_scalar_anchored_elsewhere() {
        let yaml = "x_deps: &d beta\nimplements: &i plan/p\ndependencies:\n- *d\n- gamma\n";
        assert_eq!(
            references(yaml, &["implements", "dependencies"]),
            vec![
                (
                    "implements".into(),
                    "plan/p".into(),
                    "plan/p".into(),
                    ReferenceStyle::Plain,
                    Some(Sharing::Anchored)
                ),
                (
                    "dependencies".into(),
                    "beta".into(),
                    "*d".into(),
                    ReferenceStyle::Plain,
                    Some(Sharing::Alias)
                ),
                plain("dependencies", "gamma"),
            ]
        );
    }

    #[test]
    fn reference_scalars_passes_over_a_scalar_that_reads_as_null() {
        let yaml = "phases: null\ndependencies: ~\nimplements:\nsupersedes: Null\nx: NULL\n\
                    y: !!null z\nlist:\n- ~\n- 'null'\n- \"~\"\n- !!str null\n- a\n";
        let fields = [
            "phases",
            "dependencies",
            "implements",
            "supersedes",
            "x",
            "y",
            "list",
        ];
        let quoted = |value: &str, source: &str, style| -> Found {
            ("list".into(), value.into(), source.into(), style, None)
        };
        assert_eq!(
            references(yaml, &fields),
            vec![
                // Quoted or tagged as a string, it reads as the string.
                quoted("null", "'null'", ReferenceStyle::SingleQuoted),
                quoted("~", "\"~\"", ReferenceStyle::DoubleQuoted),
                plain("list", "null"),
                plain("list", "a"),
            ]
        );
    }

    #[test]
    fn reference_scalars_indexes_an_indented_frontmatter() {
        let yaml = "  roadmap: r\n  phases:\n  - a\n  - 'b'\n";
        let found = reference_scalars(yaml, &["phases"]).unwrap();
        let sources: Vec<_> = found.iter().map(|f| &yaml[f.at.clone()]).collect();
        assert_eq!(sources, vec!["a", "'b'"]);
    }

    #[test]
    fn reference_scalars_indexes_the_file_where_the_reader_is_handed_quotes() {
        // `0123` is quoted for the reader; the range still indexes the
        // text as it was given.
        let yaml = "dependencies:\n- 0123\n- beta\n";
        assert_eq!(
            references(yaml, &["dependencies"]),
            vec![plain("dependencies", "0123"), plain("dependencies", "beta")]
        );
    }

    #[test]
    fn reference_scalars_ignores_other_keys_and_nested_mappings() {
        let yaml = "extra:\n  phases: [x]\nphases: []\n";
        assert!(references(yaml, &["phases"]).is_empty());
    }

    // -- scalars keep the type the old reader gave them --

    #[test]
    fn a_bare_word_stays_a_string_in_a_typed_field() {
        for word in BARE_WORDS {
            let yaml = format!("{}tags:\n- {word}\n- z\n", task_titled(word));
            let task: Task = from_str(&yaml).unwrap();
            assert_eq!(task.title, word);
            assert_eq!(task.tags, Some(vec![word.to_string(), "z".to_string()]));
        }
    }

    #[test]
    fn a_bare_word_stays_a_string_in_a_review_target() {
        for word in BARE_WORDS {
            let yaml = format!("kind: phase\nroadmap: {word}\nstem: {word}\n");
            assert_eq!(
                from_str::<ReviewTarget>(&yaml).unwrap(),
                ReviewTarget::Item(ItemRef::Phase {
                    roadmap: word.to_string(),
                    stem: word.to_string(),
                })
            );
        }
    }

    #[test]
    fn a_bare_word_stays_a_string_in_a_run() {
        for word in BARE_WORDS {
            let run: Run = from_str(&run_yaml(word, word, word)).unwrap();
            assert_eq!(run.id, word);
            assert_eq!(run.target, RunTarget::Roadmap(word.to_string()));
            assert_eq!(run.args.as_deref(), Some(word));
            assert_eq!(run.stop_reason.as_deref(), Some(word));
        }
    }

    #[test]
    fn a_bare_word_stays_a_string_in_an_anchor() {
        for word in BARE_WORDS {
            let yaml =
                format!("anchor_type: text-quote\nquote: {word}\nprefix: {word}\nsuffix: {word}\n");
            assert_eq!(
                from_str::<Anchor>(&yaml).unwrap(),
                Anchor::TextQuote {
                    quote: word.to_string(),
                    prefix: word.to_string(),
                    suffix: word.to_string(),
                }
            );
        }
    }

    #[test]
    fn a_bare_word_stays_a_string_in_an_unrecognised_anchor() {
        // Nothing here expects a string, so a misread word does not fail to
        // load: it would quietly come back as a number.
        for word in BARE_WORDS {
            let yaml = format!("anchor_type: heading-path\nmark: {word}\nmarks:\n- {word}\n");
            let anchor: Anchor = from_str(&yaml).unwrap();
            let Anchor::Unknown { raw, .. } = anchor else {
                panic!("expected Anchor::Unknown, got {anchor:?}");
            };
            assert_eq!(raw.get("mark"), Some(&json!(word)));
            assert_eq!(raw.get("marks"), Some(&json!([word])));
        }
    }

    #[test]
    fn a_bare_word_reads_back_as_the_writer_wrote_it() {
        for word in BARE_WORDS {
            let target = ReviewTarget::Item(ItemRef::Phase {
                roadmap: word.to_string(),
                stem: word.to_string(),
            });
            let anchor = Anchor::TextQuote {
                quote: word.to_string(),
                prefix: word.to_string(),
                suffix: word.to_string(),
            };
            let written = to_string(&target).unwrap();
            assert_eq!(from_str::<ReviewTarget>(&written).unwrap(), target);
            let written = to_string(&anchor).unwrap();
            assert_eq!(from_str::<Anchor>(&written).unwrap(), anchor);
        }
    }

    #[test]
    fn a_bare_word_stays_a_string_wherever_it_is_written() {
        let cases = [
            // In a flow sequence, before a comment, as a key, behind an
            // anchor, and after text that is not ASCII.
            ("k: [0X1F, a, -0B1]", json!({"k": ["0X1F", "a", "-0B1"]})),
            ("k: 0X1F  # c\nj: 0O7", json!({"k": "0X1F", "j": "0O7"})),
            ("0X1F: v", json!({"0X1F": "v"})),
            ("k: &a 0X1F\nj: *a", json!({"k": "0X1F", "j": "0X1F"})),
            ("t: é中 x\nk: 0X1F", json!({"t": "é中 x", "k": "0X1F"})),
            (
                "k: 0X1F\r\nj: +.nan\r\n",
                json!({"k": "0X1F", "j": "+.nan"}),
            ),
            // Already a string: quoted, a line of a block scalar, a line of
            // a scalar folded over several.
            ("k: '0X1F'\nj: \"0X1F\"", json!({"k": "0X1F", "j": "0X1F"})),
            ("k: |\n  0X1F\n  x\n", json!({"k": "0X1F\nx\n"})),
            ("k: one\n  0X1F\n  two", json!({"k": "one 0X1F two"})),
            ("k: 0X1F\n  0X1F", json!({"k": "0X1F 0X1F"})),
        ];
        for (text, expected) in cases {
            assert_eq!(from_str::<Value>(text).unwrap(), expected, "{text:?}");
        }
    }

    #[test]
    fn a_number_the_old_reader_read_stays_a_number_where_the_type_is_guessed() {
        let cases = [
            ("0x1F", json!(31)),
            ("+0x1F", json!(31)),
            ("-0x1F", json!(-31)),
            ("0o17", json!(15)),
            ("0b101", json!(5)),
            ("+12", json!(12)),
            ("-12", json!(-12)),
            ("-0", json!(0)),
            ("1e3", json!(1000.0)),
            ("1E3", json!(1000.0)),
            ("+.5", json!(0.5)),
            ("1.", json!(1.0)),
            ("-1.5e-3", json!(-0.0015)),
        ];
        for (text, expected) in cases {
            let anchor: Anchor =
                from_str(&format!("anchor_type: heading-path\nn: {text}\n")).unwrap();
            let Anchor::Unknown { raw, .. } = anchor else {
                panic!("expected Anchor::Unknown, got {anchor:?}");
            };
            assert_eq!(raw.get("n"), Some(&expected), "{text}");
        }
    }

    #[test]
    fn a_problem_after_a_bare_word_keeps_its_position() {
        let err = from_str::<Phase>("phase: 1\ntitle: 0X1F\nstatus: nearly\n").unwrap_err();
        assert_eq!((err.line(), err.column()), (Some(3), Some(9)));
    }

    #[test]
    fn a_commit_id_of_digits_and_one_e_reads_back_as_itself() {
        // Forty characters that spell a float far too large to hold. Both
        // ends of the range do, so two scalars have to be quoted.
        let head = "12345e6789012345678901234567890123456789";
        let base = "9e87654321098765432109876543210987654321";
        let yaml = format!("kind: change\nhead: {head}\nbase: {base}\n");
        assert_eq!(
            from_str::<ReviewTarget>(&yaml).unwrap(),
            ReviewTarget::Change {
                head: head.to_string(),
                base: Some(base.to_string()),
            }
        );
    }

    #[test]
    fn an_overflowing_exponent_reads_back_as_itself_in_a_run() {
        let run: Run = from_str(&run_yaml("1e999", "auth", "1e999")).unwrap();
        assert_eq!(run.id, "1e999");
        assert_eq!(run.args.as_deref(), Some("1e999"));
        assert_eq!(run.stop_reason.as_deref(), Some("1e999"));
    }

    #[test]
    fn an_unrecognised_anchor_keeps_an_overflowing_scalar_as_its_text() {
        let anchor: Anchor =
            from_str("anchor_type: heading-path\nweight: 1e999\nlimit: .inf\n").unwrap();
        let Anchor::Unknown { raw, .. } = anchor else {
            panic!("expected Anchor::Unknown, got {anchor:?}");
        };
        assert_eq!(raw.get("weight"), Some(&json!("1e999")));
        assert_eq!(raw.get("limit"), Some(&json!(".inf")));
    }

    #[test]
    fn a_number_stays_a_number_where_the_type_is_guessed() {
        let anchor: Anchor =
            from_str("anchor_type: heading-path\ndepth: 3\nweight: 1.5\nhex: 0x1F\n").unwrap();
        let Anchor::Unknown { raw, .. } = anchor else {
            panic!("expected Anchor::Unknown, got {anchor:?}");
        };
        assert_eq!(raw.get("depth"), Some(&json!(3)));
        assert_eq!(raw.get("weight"), Some(&json!(1.5)));
        assert_eq!(raw.get("hex"), Some(&json!(31)));
    }

    // -- numbers that are not finite --

    /// The spellings the old reader read as a number that is not finite.
    const NON_FINITE: [&str; 9] = [
        ".inf", ".Inf", ".INF", "+.inf", "-.inf", "-.INF", ".nan", ".NaN", ".NAN",
    ];

    #[test]
    fn thousands_of_non_finite_numbers_under_an_unknown_key_leave_the_known_fields_readable() {
        let junk: String = NON_FINITE
            .iter()
            .cycle()
            .take(6000)
            .map(|number| format!("- {number}\n"))
            .collect();
        let yaml = format!("{}junk:\n{junk}tags:\n- z\n", task_titled("T"));
        let task: Task = from_str(&yaml).unwrap();
        assert_eq!(task.project, "p");
        assert_eq!(task.title, "T");
        assert_eq!(task.status, crate::model::TaskStatus::Open);
        assert_eq!(task.priority, crate::model::Priority::High);
        assert_eq!(task.tags, Some(vec!["z".to_string()]));
    }

    #[test]
    fn thousands_of_non_finite_numbers_are_each_kept_as_their_text_where_the_type_is_guessed() {
        let marks: Vec<&str> = NON_FINITE.iter().copied().cycle().take(6000).collect();
        let yaml = format!(
            "anchor_type: heading-path\nmarks: [{}]\nafter: 3\n",
            marks.join(", ")
        );
        let anchor: Anchor = from_str(&yaml).unwrap();
        let Anchor::Unknown { raw, .. } = anchor else {
            panic!("expected Anchor::Unknown, got {anchor:?}");
        };
        assert_eq!(raw.get("marks"), Some(&json!(marks)));
        assert_eq!(raw.get("after"), Some(&json!(3)));
    }

    #[test]
    fn a_non_finite_number_is_still_a_number_where_a_float_is_asked_for() {
        #[derive(Deserialize)]
        struct Weighted {
            weight: f64,
            limits: Vec<f64>,
        }

        let weighted: Weighted = from_str("weight: -.inf\nlimits: [.inf, .NaN]\n").unwrap();
        assert_eq!(weighted.weight, f64::NEG_INFINITY);
        assert_eq!(weighted.limits[0], f64::INFINITY);
        assert!(weighted.limits[1].is_nan());
    }

    #[test]
    fn a_non_finite_number_does_not_hide_a_syntax_error_after_it() {
        // The reader reads as it goes and, where the type is guessed, it
        // refuses such a number: left bare, the number would be the problem
        // reported, though it is the open quote that keeps the file from
        // loading.
        let broken = "phase: 1\ntitle: \"T\nstatus: done\n";
        let err = from_str::<Phase>(&format!("junk: [.inf, .nan, 1e999]\n{broken}")).unwrap_err();
        let twin = from_str::<Phase>(&format!("junk: [abcd, abcd, abcde]\n{broken}")).unwrap_err();
        assert_eq!(err, twin);
        assert_eq!((err.line(), err.column()), (Some(3), Some(8)));
    }

    // -- mappings keep the old reader's rules --

    const PHASE: &str = "phase: 1\ntitle: T\nstatus: done\n";

    #[test]
    fn a_merge_key_is_not_expanded() {
        let phase: Phase = from_str(&format!("{PHASE}<<: {{commit: abc}}\n")).unwrap();
        assert_eq!(phase.commit, None);
    }

    #[test]
    fn a_repeated_unknown_key_is_ignored() {
        let phase: Phase = from_str(&format!("{PHASE}bogus: 1\nbogus: 2\n")).unwrap();
        assert_eq!(phase.title, "T");
        assert_eq!(phase.status, PhaseStatus::Done);
    }

    #[test]
    fn a_repeated_known_field_is_an_error() {
        let err = from_str::<Phase>(&format!("{PHASE}title: U\n")).unwrap_err();
        assert!(err.problem().contains("duplicate field `title`"), "{err:?}");
    }

    #[test]
    fn a_quoted_scalar_continued_below_its_key_reads_as_the_old_reader_did() {
        let phase: Phase = from_str("phase: 1\ntitle: \"a\nb\"\nstatus: done\n").unwrap();
        assert_eq!(phase.title, "a b");
    }

    #[test]
    fn a_binary_tagged_string_is_its_text() {
        let task: Task = from_str(&task_titled("!!binary aGk=")).unwrap();
        assert_eq!(task.title, "aGk=");
    }

    // -- a block scalar that runs into the end of the text --

    #[test]
    fn a_block_scalar_at_the_end_of_the_text_has_no_final_line_break() {
        let cases = [
            // Clip, keep and folded all lose the break the text never had.
            ("k: |\n  foo", json!({"k": "foo"})),
            ("k: |+\n  foo", json!({"k": "foo"})),
            ("k: >\n  foo\n  bar", json!({"k": "foo bar"})),
            ("k: >+\n  foo\n  bar", json!({"k": "foo bar"})),
            ("k: |\r\n  foo", json!({"k": "foo"})),
            // Interior breaks are untouched.
            ("k: |\n\n  foo", json!({"k": "\nfoo"})),
            ("k: |\n  foo\n\n  bar", json!({"k": "foo\n\nbar"})),
            // As a sequence item and nested.
            ("- a\n- |\n  foo\n  bar", json!(["a", "foo\nbar"])),
            ("k:\n  j: |\n    foo", json!({"k": {"j": "foo"}})),
            ("k:\n- j: |\n    foo", json!({"k": [{"j": "foo"}]})),
            // With a header comment, a tag and an indentation indicator.
            ("k: | # c\n  foo", json!({"k": "foo"})),
            ("k: !!str |\n  foo", json!({"k": "foo"})),
            ("k: |2\n    foo", json!({"k": "  foo"})),
            ("k: |+2\n    foo", json!({"k": "  foo"})),
            ("k: >2-\n    foo", json!({"k": "  foo"})),
            // A key that itself contains an indicator.
            ("'x|y': >\n  foo", json!({"x|y": "foo"})),
            // A block scalar's own text that looks like a header.
            ("k: |\n  a: |\n    nested", json!({"k": "a: |\n  nested"})),
            // A blank line under the header of a file with CRLF line endings.
            ("k: |\r\n\r\n  foo", json!({"k": "\nfoo"})),
            // A last line that looks blank and is content: a space that is
            // not ASCII, a tab, and spaces past the indentation.
            ("k: |\n  \u{3000}", json!({"k": "\u{3000}"})),
            ("k: |\n  foo\n  \u{3000}", json!({"k": "foo\n\u{3000}"})),
            ("k: |+\n  foo\n  \u{a0}", json!({"k": "foo\n\u{a0}"})),
            ("k: >\n  foo\n  \u{a0}", json!({"k": "foo \u{a0}"})),
            ("k: |\n  foo\n  \t", json!({"k": "foo\n\t"})),
            ("k: |\n  foo\n   ", json!({"k": "foo\n "})),
            ("k: |2\n    foo\n   ", json!({"k": "  foo\n "})),
            ("k: |2\n   ", json!({"k": " "})),
        ];
        for (text, expected) in cases {
            assert_eq!(from_str::<Value>(text).unwrap(), expected, "{text:?}");
        }
    }

    #[test]
    fn a_block_scalar_that_is_terminated_keeps_its_line_breaks() {
        let cases = [
            // Strip never had one to lose.
            ("k: |-\n  foo", json!({"k": "foo"})),
            // The text ends with a line break.
            ("k: |\n  foo\n", json!({"k": "foo\n"})),
            ("k: |+\n  foo\n\n", json!({"k": "foo\n\n"})),
            // A file with CRLF line endings: what is left of the last line's
            // ending is still a line break.
            ("k: |\r\n  foo\r", json!({"k": "foo\n"})),
            (
                "a: 1\r\nk: >\r\n  foo\r\n  bar\r",
                json!({"a": 1, "k": "foo bar\n"}),
            ),
            // The block scalar is not the last node.
            ("a: |\n  x\nk: plain", json!({"a": "x\n", "k": "plain"})),
            ("k: |\n  x\nz: {}", json!({"k": "x\n", "z": {}})),
            // Only the last of two is unterminated.
            ("a: |\n  x\nk: |\n  y", json!({"a": "x\n", "k": "y"})),
            // The last line is spaces within the indentation: an empty
            // line, with the break before it in the text.
            ("k: |\n  foo\n  ", json!({"k": "foo\n"})),
            ("k: |\n  foo\n ", json!({"k": "foo\n"})),
            ("k: |+\n  foo\n\n  ", json!({"k": "foo\n\n"})),
            ("k: |2\n    foo\n  ", json!({"k": "  foo\n"})),
        ];
        for (text, expected) in cases {
            assert_eq!(from_str::<Value>(text).unwrap(), expected, "{text:?}");
        }
    }

    // -- U+2028 and U+2029 --

    #[test]
    fn a_line_separator_in_a_quoted_scalar_reads_as_a_break_and_keeps_the_next_key() {
        for separator in ['\u{2028}', '\u{2029}'] {
            // What the old writer produced for the title `a<separator>b`.
            let task: Task = from_str(&task_titled(&format!("'a{separator}  b'"))).unwrap();
            assert_eq!(task.title, "a b");
            assert_eq!(task.project, "p");
            assert_eq!(task.status, crate::model::TaskStatus::Open);
        }
    }

    #[test]
    fn a_line_separator_in_a_block_scalar_reads_as_a_break_and_keeps_the_next_key() {
        // What the old writer produced for `one\ntwo<LS>three\n`.
        let task: Task = from_str(&task_titled("|\n  one\n  two\u{2028}  three")).unwrap();
        assert_eq!(task.title, "one\ntwo\nthree\n");
        assert_eq!(task.status, crate::model::TaskStatus::Open);
    }

    #[test]
    fn a_line_separator_ending_a_block_scalar_keeps_the_next_key() {
        // What the old writer produced for `one\ntwo<LS>`: the separator is
        // the only thing between the scalar and the key after it.
        let yaml = "project: p\ntitle: |\n  one\n  two\u{2028}status: open\npriority: high\n\
                    created: 2026-03-14\n";
        let task: Task = from_str(yaml).unwrap();
        assert_eq!(task.title, "one\ntwo\n");
        assert_eq!(task.status, crate::model::TaskStatus::Open);
        assert_eq!(task.priority, crate::model::Priority::High);
    }

    // -- errors --

    #[test]
    fn a_bare_null_for_a_required_string_is_an_error_with_its_position() {
        for null in ["", " ~", " null"] {
            let err =
                from_str::<Phase>(&format!("phase: 1\ntitle:{null}\nstatus: done\n")).unwrap_err();
            assert_eq!(err.line(), Some(2), "{err:?}");
            assert!(err.column().is_some(), "{err:?}");
            assert!(!err.problem().is_empty(), "{err:?}");
            assert_eq!(err.document(), None);
        }
    }

    #[test]
    fn an_optional_field_left_empty_is_absent() {
        let phase: Phase = from_str(&format!("{PHASE}commit:\ntags: ~\n")).unwrap();
        assert_eq!(phase.commit, None);
        assert_eq!(phase.tags, None);
    }

    #[test]
    fn a_problem_is_one_line_of_text_without_its_position() {
        let cases = [
            // A type error, a syntax error and a structural one.
            ("phase: 1\ntitle: T\nstatus: nearly\n", 3),
            ("phase: 1\ntitle: \"T\nstatus: done\n", 2),
            ("phase: 1\ntitle: T\nstatus: done\ntags: nope\n", 4),
        ];
        for (text, line) in cases {
            let err = from_str::<Phase>(text).unwrap_err();
            assert_eq!(err.line(), Some(line), "{err:?}");
            assert!(!err.problem().is_empty(), "{err:?}");
            assert!(!err.problem().contains('\n'), "{err:?}");
            assert!(!err.problem().contains(" at line "), "{err:?}");
            assert_eq!(
                err.to_string(),
                format!(
                    "{} at line {line}, column {}",
                    err.problem(),
                    err.column().unwrap()
                )
            );
        }
    }

    #[test]
    fn a_mistyped_value_says_what_was_found() {
        let err = from_str::<Phase>("phase: 1\ntitle: T\nstatus: nearly\n").unwrap_err();
        assert!(
            err.problem().contains("unknown variant `nearly`"),
            "{err:?}"
        );
        assert_eq!((err.line(), err.column()), (Some(3), Some(9)));
    }

    // -- a problem is placed in the text as it was given --

    /// The line and column of the problem reading `text` as a phase.
    fn position(text: &str) -> (u64, u64) {
        let err = from_str::<Phase>(text).unwrap_err();
        (err.line().unwrap(), err.column().unwrap())
    }

    /// Asserts that the problem in `text` is reported at `expected`, and
    /// that so is the one in `twin`: the same text, character for character,
    /// but for holding nothing the adapter rewrites, so the position is the
    /// reader's own.
    fn assert_placed_like_its_twin(text: &str, twin: &str, expected: (u64, u64)) {
        assert_eq!(position(twin), expected, "the twin {twin:?}");
        assert_eq!(position(text), expected, "{text:?}");
    }

    #[test]
    fn a_problem_after_a_line_separator_keeps_its_line() {
        for separator in ['\u{2028}', '\u{2029}'] {
            for eol in ["\n", "\r\n", "\r"] {
                assert_placed_like_its_twin(
                    &format!("phase: 1{eol}title: 'a{separator}  b'{eol}status: nearly{eol}"),
                    &format!("phase: 1{eol}title: 'a   b'{eol}status: nearly{eol}"),
                    (3, 9),
                );
            }
            // Three of them, in two scalars.
            assert_placed_like_its_twin(
                &format!(
                    "phase: 1\ntitle: 'a{separator}  b{separator}  c'\n\
                     commit: \"d{separator}  e\"\nstatus: nearly\n"
                ),
                "phase: 1\ntitle: 'a   b   c'\ncommit: \"d   e\"\nstatus: nearly\n",
                (4, 9),
            );
        }
    }

    #[test]
    fn a_problem_on_the_line_of_a_bare_word_keeps_its_column() {
        let cases = [
            // After one quoted word, after two, and after two numbers that
            // are not finite.
            (
                "{phase: 1, title: 0X1F, status: nearly}\n",
                "{phase: 1, title: abcd, status: nearly}\n",
                (1, 33),
            ),
            (
                "{title: 0X1F, commit: -0B1, phase: 1, status: nearly}\n",
                "{title: abcd, commit: abcd, phase: 1, status: nearly}\n",
                (1, 47),
            ),
            (
                "{junk: .inf, more: .NaN, phase: 1, title: T, status: nearly}\n",
                "{junk: abcd, more: abcd, phase: 1, title: T, status: nearly}\n",
                (1, 54),
            ),
            // A byte order mark that opens the line is not a column.
            (
                "\u{feff}{phase: 1, title: 0X1F, status: nearly}\n",
                "\u{feff}{phase: 1, title: abcd, status: nearly}\n",
                (1, 33),
            ),
        ];
        for (text, twin, expected) in cases {
            assert_placed_like_its_twin(text, twin, expected);
        }
    }

    #[test]
    fn a_problem_on_a_line_that_is_not_ascii_keeps_its_column() {
        // A column is a character, whatever its width in bytes.
        assert_placed_like_its_twin(
            "{title: é中文, commit: 0X1F, phase: 1, status: nearly}\n",
            "{title: é中文, commit: abcd, phase: 1, status: nearly}\n",
            (1, 46),
        );
        // A separator, a bare word and a number that is not finite, all
        // ahead of the problem on its line.
        assert_placed_like_its_twin(
            "{title: 'é\u{2028} 中', commit: 0X1F, junk: .inf, phase: 1, status: nearly}\n",
            "{title: 'é  中', commit: abcd, junk: abcd, phase: 1, status: nearly}\n",
            (1, 61),
        );
    }

    #[test]
    fn a_problem_after_every_kind_of_rewrite_keeps_its_position() {
        // Two numbers that are not finite, a bare word, two separators and
        // a block scalar that runs into the end of the text.
        assert_placed_like_its_twin(
            "junk: [.inf, .nan]\ncommit: 0X1F\ntitle: 'a\u{2028}  b\u{2029}  c'\nphase: 1\n\
             status: |\n  nearly",
            "junk: [abcd, abcd]\ncommit: abcd\ntitle: 'a   b   c'\nphase: 1\n\
             status: |\n  nearly\n",
            (6, 3),
        );
    }

    #[test]
    fn a_problem_in_a_block_scalar_at_the_end_of_the_text_keeps_its_position() {
        // The header gains a character, loses none, or swaps one.
        for header in ["|", ">", "|+", "|2", "|+2"] {
            let text = format!("phase: 1\ntitle: T\nstatus: {header}\n  nearly");
            assert_placed_like_its_twin(&text, &format!("{text}\n"), (4, 3));
        }
    }

    #[test]
    fn a_problem_at_a_rewritten_word_or_separator_is_placed_there() {
        // The quoted word is itself the problem.
        assert_eq!(position("phase: 1\ntitle: T\nstatus: 0X1F\n"), (3, 9));
        assert_eq!(
            position("{title: 0X1F, phase: 1, status: +.nan}\n"),
            (1, 33)
        );
        // A separator is a character of its line, so what follows it is
        // further along that line, not on the next one.
        assert_eq!(
            position("phase: 1\ntitle: T\u{2028}status: nearly\n"),
            (2, 18)
        );
        assert_eq!(
            position("phase: 1\ntitle: \"T\u{2028}\" x\nstatus: done\n"),
            (2, 13)
        );
    }

    #[test]
    fn a_syntax_error_after_a_rewrite_keeps_its_position() {
        let cases = [
            (
                "title: 'a\u{2028}  b'\nphase: 1\nstatus: \"done\n",
                "title: 'a   b'\nphase: 1\nstatus: \"done\n",
                (3, 9),
            ),
            (
                "junk: .inf\ncommit: 0X1F\nphase: 1\ntitle: T\nstatus: [done\n",
                "junk: abcd\ncommit: abcd\nphase: 1\ntitle: T\nstatus: [done\n",
                (5, 9),
            ),
            (
                "{junk: .inf, commit: 0X1F, phase: 1, title: \"T}\n",
                "{junk: abcd, commit: abcd, phase: 1, title: \"T}\n",
                (1, 45),
            ),
        ];
        for (text, twin, expected) in cases {
            assert_placed_like_its_twin(text, twin, expected);
        }
    }

    #[test]
    fn a_place_is_traced_back_through_every_pass() {
        let mut text = Rewritten::new("ab\u{2028}cd0X1Fef");
        text.apply(line_separators_as_breaks(text.as_str()));
        text.apply([Replacement {
            at: 5..9,
            with: "'0X1F'".to_string(),
        }]);
        assert_eq!(text.as_str(), "ab\ncd'0X1F'ef");

        // Before a replacement, on it, inside it, and after it. The
        // separator is three bytes of the original.
        let traced: Vec<usize> = (0..=text.as_str().len())
            .map(|at| text.original_offset(at))
            .collect();
        assert_eq!(traced, [0, 1, 2, 5, 6, 7, 7, 7, 7, 7, 7, 11, 12, 13]);
    }

    // -- what the writer writes --
    //
    // These pin rdm's on-disk format. A change to the text expected here
    // reformats every plan file the next time rdm writes it.

    /// The text written for `value` where another value follows it.
    fn written(value: &str) -> String {
        to_string(&json!({"k": value, "z": 1})).unwrap()
    }

    /// The text written for `value` where it is the last value.
    fn written_last(value: &str) -> String {
        to_string(&json!({"k": value})).unwrap()
    }

    #[test]
    fn a_string_that_reads_as_itself_is_written_bare() {
        for value in [
            "plain",
            "two words",
            "it's",
            "a \"q\" b",
            "back\\slash",
            "---a",
            "héllo 日本語",
        ] {
            assert_eq!(written(value), format!("k: {value}\nz: 1\n"));
        }
    }

    #[test]
    fn a_string_that_would_be_misread_is_double_quoted() {
        let cases = [
            ("fix: the parser", r#""fix: the parser""#),
            ("", r#""""#),
            ("true", r#""true""#),
            ("null", r#""null""#),
            ("~", r#""~""#),
            ("12", r#""12""#),
            ("1.5", r#""1.5""#),
            ("0755", r#""0755""#),
            ("- item", r#""- item""#),
            ("#hash", r##""#hash""##),
            ("@at", r#""@at""#),
            (" lead", r#"" lead""#),
            ("trail ", r#""trail ""#),
            // A double quote and a backslash inside the quotes are escaped;
            // a single quote is not.
            ("say \"hi\": now", r#""say \"hi\": now""#),
            ("C:\\x: y", r#""C:\\x: y""#),
            ("it's: here", r#""it's: here""#),
        ];
        for (value, expected) in cases {
            assert_eq!(
                written(value),
                format!("k: {expected}\nz: 1\n"),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_date_a_timestamp_and_a_yes_are_written_bare() {
        for value in [
            "yes",
            "no",
            "on",
            "off",
            "2026-03-14",
            "2026-03-14T10:00:00Z",
        ] {
            assert_eq!(written(value), format!("k: {value}\nz: 1\n"));
        }

        // And as the models hold them.
        let task: Task = from_str(&format!("{}tags:\n- yes\n", task_titled("T"))).unwrap();
        assert_eq!(
            to_string(&task).unwrap(),
            "project: p\ntitle: T\nstatus: open\npriority: high\ncreated: 2026-03-14\n\
             tags:\n- yes\n"
        );
        let run: Run = from_str(&run_yaml("r", "auth", "on")).unwrap();
        assert_eq!(
            to_string(&run).unwrap(),
            "id: r\nproject: rdm\ndriver: autopilot\nroadmap: auth\nargs: on\nstatus: open\n\
             started: 2026-09-24T15:30:12.345Z\nstop_reason: on\nunits: []\n"
        );
    }

    #[test]
    fn a_number_look_alike_the_old_writer_left_bare_is_quoted() {
        for value in ["nan", "1_000", "0X1F", "1e999"] {
            assert_eq!(written(value), format!("k: \"{value}\"\nz: 1\n"));
        }
    }

    #[test]
    fn a_multi_line_string_is_a_literal_block_scalar() {
        let cases = [
            // The header says how the value ends: with no line break, with
            // one, with more.
            ("a\nb", "k: |-\n  a\n  b\nz: 1\n"),
            ("a\nb\n", "k: |\n  a\n  b\nz: 1\n"),
            ("a\nb\n\n", "k: |+\n  a\n  b\n\nz: 1\n"),
            // A line that ends in a space, and one that starts with a tab.
            ("a \nb", "k: |-\n  a \n  b\nz: 1\n"),
            ("\ta\nb", "k: |-\n  \ta\n  b\nz: 1\n"),
            // A first line that starts with a space, and a leading line
            // break.
            (" a\nb", "k: |2-\n   a\n  b\nz: 1\n"),
            ("\na", "k: |-\n\n  a\nz: 1\n"),
        ];
        for (value, expected) in cases {
            assert_eq!(written(value), expected, "{value:?}");
        }
    }

    #[test]
    fn a_string_no_block_scalar_can_carry_is_one_quoted_line() {
        let cases = [
            ("a\u{2028}b", r#""a\Lb""#),
            ("a\u{2029}b", r#""a\Pb""#),
            ("a\u{85}b", r#""a\Nb""#),
            ("a\nb\u{2028}\n", r#""a\nb\L\n""#),
            ("a\r\n", r#""a\r\n""#),
            ("a\tb", r#""a\tb""#),
        ];
        for (value, expected) in cases {
            assert_eq!(
                written(value),
                format!("k: {expected}\nz: 1\n"),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_long_single_line_string_stays_on_one_line() {
        for value in ["x".repeat(200), format!("{}word", "word ".repeat(49))] {
            assert_eq!(written(&value), format!("k: {value}\nz: 1\n"));
        }
    }

    #[test]
    fn an_empty_line_follows_a_block_scalar_that_ends_the_text_with_a_line_break() {
        let cases = [
            // One line break, several, and nothing but line breaks.
            (json!({"k": "a\n"}), "k: |\n  a\n\n"),
            (json!({"k": "a\nb\n"}), "k: |\n  a\n  b\n\n"),
            (json!({"k": "a\n\n\n"}), "k: |+\n  a\n\n\n\n"),
            (json!({"k": "\n"}), "k: |+\n\n\n"),
            (json!({"k": "\n\n"}), "k: |+\n\n\n\n"),
            // The last item of a list, and the last value of a nested
            // mapping.
            (json!({"k": ["x", "a\n"]}), "k:\n- x\n- |\n  a\n\n"),
            (json!({"k": {"j": "a\n"}}), "k:\n  j: |\n    a\n\n"),
        ];
        for (value, expected) in cases {
            let text = to_string(&value).unwrap();
            assert_eq!(text, expected, "{value}");
            // The reader is handed the text without the line break before
            // the closing delimiter, and still finds the value whole.
            let read: Value = from_str(text.strip_suffix('\n').unwrap()).unwrap();
            assert_eq!(read, value);
        }
    }

    #[test]
    fn no_empty_line_follows_any_other_last_value() {
        // A block scalar that ends in a line break and is not last.
        assert_eq!(written("a\nb\n"), "k: |\n  a\n  b\nz: 1\n");
        assert_eq!(
            to_string(&json!({"k": ["a\n", "x"]})).unwrap(),
            "k:\n- |\n  a\n- x\n"
        );

        let cases = [
            // A block scalar that does not end in a line break.
            ("a\nb", "k: |-\n  a\n  b\n"),
            // A string that ends in a line break and is quoted.
            ("a\u{2028}\n", "k: \"a\\L\\n\"\n"),
            ("a\r\n", "k: \"a\\r\\n\"\n"),
            // A bare one.
            ("plain", "k: plain\n"),
        ];
        for (value, expected) in cases {
            assert_eq!(written_last(value), expected, "{value:?}");
        }
    }

    #[test]
    fn an_unrecognised_anchor_with_awkward_keys_and_values_reads_back_as_written() {
        let raw = json!({
            "anchor_type": "heading-path",
            "yes": "yes",
            "null": "null",
            "1": "1",
            "": "",
            "a: b": "a: b",
            "list": ["yes", "null", "1", "", "a: b", 1, null, true],
        });
        let anchor = Anchor::Unknown {
            anchor_type: "heading-path".to_string(),
            raw: raw.clone(),
        };

        let text = to_string(&anchor).unwrap();
        assert_eq!(
            text,
            r#""": ""
"1": "1"
"a: b": "a: b"
anchor_type: heading-path
list:
- yes
- "null"
- "1"
- ""
- "a: b"
- 1
- null
- true
"null": "null"
yes: yes
"#
        );
        let Anchor::Unknown { raw: read, .. } = from_str::<Anchor>(&text).unwrap() else {
            panic!("expected Anchor::Unknown");
        };
        assert_eq!(read, raw);
    }

    // -- unknown keys carried over to a document of another type --

    /// Every top-level key of `text`, kept as unknown, then the ones that
    /// carry over to a type that declares `declared`, written after a
    /// one-key mapping.
    fn carried_over(text: &str, declared: &[&str]) -> Result<String, FrontmatterError> {
        let (_, entries) = read_typed_with_entries::<Value>(text).unwrap();
        let mut written = serialized_entries(&json!({"k": "v"})).unwrap();
        written.extend_from_slice(UnknownKeys::undeclared_in(&entries, declared).entries());
        write_entries(&written)
    }

    #[test]
    fn an_alias_to_an_anchor_on_a_kept_entry_still_carries_over() {
        let text = "dropped: 1\nbase: &b 2\ncopy: *b\nown: [&o 3, *o]\n";
        assert_eq!(
            carried_over(text, &["dropped"]).unwrap(),
            "k: v\nbase: &b 2\ncopy: *b\nown: [&o 3, *o]\n"
        );
    }

    #[test]
    fn an_alias_to_an_anchor_on_a_dropped_entry_is_refused_on_write() {
        let text = "base: &b 2\nkept: 1\ncopy: *b\n";
        let err = carried_over(text, &["base"]).unwrap_err();
        assert!(err.problem().contains("`copy`"), "{err}");
        assert!(err.problem().contains("`*b`"), "{err}");
    }
}
