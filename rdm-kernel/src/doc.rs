//! The generic document: a frontmatter of top-level entries, each kept
//! as its source text, and a markdown body.
//!
//! Every stored document, of whatever kind, is read into a [`Doc`] and
//! written from one. A [`Doc`] does not know which kind it holds and parses
//! no value; typing happens only in a view built over it by the crate that
//! defines the kind, which reads the view from a [`Doc`] and renders it back
//! into one.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::error::{Error, FrontmatterError, Result};
use crate::frontmatter::{self, Entry, FieldValue, UnknownKeys};
use crate::markdown::{self, lines_before};

/// A document seen generically: its top-level frontmatter entries in
/// file order, each kept as its source text, and its markdown body.
///
/// An entry's text runs from its key through the end of its value. Nothing
/// in it is parsed into a model, so a value keeps its exact spelling
/// (`1.10`, `0123456`, `yes`), quoting, tags, anchors and layout. A key
/// written twice is two entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doc {
    entries: Vec<Entry>,
    body: String,
}

impl Doc {
    /// A document of `entries` and `body`.
    pub fn from_parts(entries: Vec<Entry>, body: String) -> Doc {
        Doc { entries, body }
    }

    /// A typed view's document: `declared`, the entries of the keys the
    /// view declares as it writes them, then the entries of `unknown`, the
    /// keys it does not declare, as they were read, then `body`. A key it
    /// does not declare inside one of its own values goes back into the
    /// mapping it was read from, after the keys written there.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::doc::Doc;
    /// use rdm_kernel::frontmatter::{UnknownKeys, read_entries};
    ///
    /// let read = read_entries("title: Old\nowner_tool: 1.10\n").unwrap().unwrap();
    /// let unknown = UnknownKeys::undeclared_in(&read, &["title"]);
    /// let declared = read_entries("title: New\n").unwrap().unwrap();
    /// let doc = Doc::from_view(declared, &unknown, "Body.\n".to_string()).unwrap();
    /// assert_eq!(doc.render().unwrap(), "---\ntitle: New\nowner_tool: 1.10\n---\n\nBody.\n");
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterParse`] if the value of a key nested in a
    /// declared one refers by alias to an anchor that is not written before
    /// it.
    pub fn from_view(declared: Vec<Entry>, unknown: &UnknownKeys, body: String) -> Result<Doc> {
        let mut entries = unknown
            .placed_in(declared)
            .map_err(Error::FrontmatterParse)?;
        entries.extend_from_slice(unknown.entries());
        Ok(Doc { entries, body })
    }

    /// The document's entries and body, taken apart.
    pub fn into_parts(self) -> (Vec<Entry>, String) {
        (self.entries, self.body)
    }

    /// The document's top-level entries, in file order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Reads a markdown document with YAML frontmatter into its entries and
    /// body.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::doc::Doc;
    ///
    /// let content = "---\nproject: p\ntitle: Fix it\nowner_tool: 1.10\n---\n\nBody.\n";
    /// let doc = Doc::parse(content).unwrap();
    /// assert_eq!(doc.keys().collect::<Vec<_>>(), ["project", "title", "owner_tool"]);
    /// assert_eq!(doc.entry("owner_tool"), Some("owner_tool: 1.10"));
    /// assert_eq!(doc.body(), "Body.\n");
    /// assert_eq!(doc.render().unwrap(), content);
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterMissing`] if the content lacks frontmatter
    /// delimiters, or [`Error::FrontmatterParse`] if the frontmatter is not
    /// YAML or is a value other than a mapping, which has no entries. The
    /// reported line counts from the top of `content`.
    pub fn parse(content: &str) -> Result<Doc> {
        let (yaml, body) = markdown::split_frontmatter(content)?;
        let entries = frontmatter::read_entries(yaml)
            .map_err(|err| Error::FrontmatterParse(err.after_lines(lines_before(content, yaml))))?
            .ok_or_else(|| {
                Error::FrontmatterParse(FrontmatterError::new(
                    "the frontmatter is not a mapping of keys to values",
                    None,
                ))
            })?;
        Ok(Doc {
            entries,
            body: body.to_string(),
        })
    }

    /// Renders the document back to a markdown string with YAML frontmatter:
    /// each entry's text, in order, then the body.
    ///
    /// A document in rdm's on-disk format — what rdm itself writes, with or
    /// without top-level keys another tool added — is rendered back byte
    /// for byte. In a file shaped by hand, what lies between entries
    /// (comments, empty lines) is not kept, CRLF line breaks become line
    /// feeds, and a frontmatter indented as a whole is written at column 0:
    /// the entries are normalised the way a typed write normalises them.
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterParse`] if an entry refers by alias to an
    /// anchor no entry of the document defines.
    pub fn render(&self) -> Result<String> {
        let yaml = frontmatter::write_entries(&self.entries).map_err(Error::FrontmatterParse)?;
        Ok(markdown::join_frontmatter(&yaml, &self.body))
    }

    /// The top-level frontmatter keys, in file order, a repeated key as
    /// often as it is written.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(Entry::key)
    }

    /// The source text of the first entry whose key is `key`, from the key
    /// through the end of its value, or `None` when no entry has that key.
    #[must_use]
    pub fn entry(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| entry.key() == key)
            .map(Entry::text)
    }

    /// The markdown body below the frontmatter.
    #[must_use]
    pub fn body(&self) -> &str {
        &self.body
    }

    /// Sets the frontmatter field `key` to `value`, written as rdm writes
    /// YAML: in the place of the field's entry when it has one, any later
    /// entry of the same key dropped, or after the last entry. The other
    /// entries keep their text.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::doc::Doc;
    ///
    /// let mut doc = Doc::parse("---\ntitle: Fix it\nversion: 1.10\n---\n\nBody.\n").unwrap();
    /// doc.set_field("acme_blocks", &["rdm:task/t2"]).unwrap();
    /// assert_eq!(
    ///     doc.render().unwrap(),
    ///     "---\ntitle: Fix it\nversion: 1.10\nacme_blocks:\n- rdm:task/t2\n---\n\nBody.\n"
    /// );
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterParse`] if `value` cannot be written as
    /// YAML. The document is then as it was.
    pub fn set_field<T: Serialize + ?Sized>(&mut self, key: &str, value: &T) -> Result<()> {
        let field = BTreeMap::from([(key, value)]);
        let entry = frontmatter::serialized_entries(&field)
            .map_err(Error::FrontmatterParse)?
            .pop();
        self.set_entry(key, entry);
        Ok(())
    }

    /// The value of each frontmatter field, as
    /// [`read_values`](frontmatter::read_values) reads it: under its key, in
    /// file order, a repeated key as often as it is written.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::doc::Doc;
    /// use rdm_kernel::frontmatter::FieldValue;
    ///
    /// let doc = Doc::parse("---\nversion: 1.10\n---\n").unwrap();
    /// let version = FieldValue::Scalar { text: "1.10".to_string(), quoted: false };
    /// assert_eq!(doc.values().unwrap(), [("version".to_string(), Ok(version))]);
    /// ```
    ///
    /// # Errors
    ///
    /// As [`render`](Self::render).
    #[allow(clippy::type_complexity)]
    pub fn values(
        &self,
    ) -> Result<Vec<(String, std::result::Result<FieldValue, FrontmatterError>)>> {
        let yaml = frontmatter::write_entries(&self.entries).map_err(Error::FrontmatterParse)?;
        frontmatter::read_values(&yaml).map_err(Error::FrontmatterParse)
    }

    /// Removes the frontmatter field `key`, every entry of it; nothing when
    /// the document has none. An entry whose value refers by alias to an
    /// anchor only the removed one defines makes [`render`](Self::render)
    /// refuse the document.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::doc::Doc;
    ///
    /// let mut doc = Doc::parse("---\ntitle: Fix it\nversion: 1.10\n---\n").unwrap();
    /// doc.remove_field("title");
    /// assert_eq!(doc.keys().collect::<Vec<_>>(), ["version"]);
    /// ```
    pub fn remove_field(&mut self, key: &str) {
        self.set_entry(key, None);
    }

    /// Sets the entry under `key`: `Some(entry)` takes the place of the
    /// first entry whose key is `key`, any later ones dropped, or is
    /// appended after the last entry when there is none; `None` removes
    /// every entry whose key is `key`.
    ///
    /// `entry`'s own key must be `key`. An entry left referring by alias to
    /// an anchor only a removed entry defined is marked so that
    /// [`render`](Self::render) refuses it rather than write an alias to
    /// nothing.
    pub(crate) fn set_entry(&mut self, key: &str, entry: Option<Entry>) {
        debug_assert!(entry.as_ref().is_none_or(|entry| entry.key() == key));
        let mut entry = entry;
        let mut entries = Vec::with_capacity(self.entries.len() + 1);
        for existing in self.entries.drain(..) {
            if existing.key() == key {
                entries.extend(entry.take());
            } else {
                entries.push(existing);
            }
        }
        entries.extend(entry);
        self.entries = frontmatter::UnknownKeys::undeclared_in(&entries, &[])
            .entries()
            .to_vec();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_key_is_two_entries() {
        let doc = Doc::parse("---\ndup: 1\nother: x\ndup: 2\n---\n").unwrap();
        assert_eq!(doc.keys().filter(|key| *key == "dup").count(), 2);
        assert_eq!(doc.entry("dup"), Some("dup: 1"));
    }

    #[test]
    fn setting_a_field_leaves_every_other_entry_as_written() {
        let content = "---\na: 1.10\ndup: old\nb: 'x'  # why\ndup: older\nc: [1,2]\n---\n\nBody.\n";
        let mut doc = Doc::parse(content).unwrap();
        doc.set_field("dup", "1.10").unwrap();
        doc.set_field("new", &serde_json::json!({ "k": [true, 7] }))
            .unwrap();
        let entries: Vec<&str> = doc.entries().iter().map(Entry::text).collect();
        assert_eq!(entries[0], "a: 1.10");
        assert_eq!(
            Doc::parse(&doc.render().unwrap()).unwrap().entry("dup"),
            Some(entries[1])
        );
        assert!(entries[2].starts_with("b: 'x'"), "{entries:?}");
        assert_eq!(entries[3], "c: [1,2]");
        assert_eq!(
            doc.keys().collect::<Vec<_>>(),
            ["a", "dup", "b", "c", "new"]
        );
        assert_eq!(doc.body(), "Body.\n");
        let read = frontmatter::read_values("new:\n  k:\n  - true\n  - 7\n").unwrap();
        assert_eq!(
            frontmatter::read_values(doc.entry("new").unwrap()).unwrap(),
            read
        );

        doc.remove_field("dup");
        doc.remove_field("absent");
        assert_eq!(doc.keys().collect::<Vec<_>>(), ["a", "b", "c", "new"]);
    }

    #[test]
    fn a_field_replacing_an_anchor_another_entry_refers_to_is_not_written() {
        let mut doc = Doc::parse("---\na: &x [1]\nb: *x\n---\n").unwrap();
        doc.set_field("a", &1).unwrap();
        assert!(matches!(doc.render(), Err(Error::FrontmatterParse(_))));
    }

    #[test]
    fn a_frontmatter_that_is_not_a_mapping_is_refused() {
        for content in ["---\njust words\n---\n", "---\n- a\n- b\n---\n"] {
            assert!(
                matches!(Doc::parse(content), Err(Error::FrontmatterParse(_))),
                "{content:?}"
            );
        }
    }

    #[test]
    fn a_syntax_error_is_reported_at_its_line_in_the_file() {
        let Err(Error::FrontmatterParse(err)) = Doc::parse("---\na: 1\nb: [unclosed\n---\n") else {
            panic!("expected a FrontmatterParse error");
        };
        assert!(err.line().is_some_and(|line| line >= 3), "{err}");
    }
}
