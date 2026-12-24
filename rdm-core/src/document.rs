use serde::Serialize;
/// Generic document wrapper combining YAML frontmatter with a markdown body.
use serde::de::DeserializeOwned;

use crate::error::{Error, Result};
use rdm_kernel::doc::Doc;
use rdm_kernel::error::FrontmatterError;
use rdm_kernel::frontmatter;
use rdm_kernel::markdown::{self, lines_before};

use rdm_kernel::frontmatter::{Nested, UnknownKeys};

/// A frontmatter type that names the keys it reads.
///
/// [`Document::parse`] keeps every other key in [`Document::unknown`], so a
/// key rdm does not know survives a rewrite.
pub trait DeclaredKeys {
    /// Every top-level frontmatter key this type reads.
    fn declared_keys() -> &'static [&'static str];

    /// The mappings this type holds in its values, whose own undeclared keys
    /// are kept too. None unless the type says otherwise: a key nested in a
    /// value not listed here is dropped when the document is written.
    fn nested() -> &'static [Nested] {
        &[]
    }
}

/// A document with typed frontmatter and a free-form markdown body: a
/// typed view of a [`Doc`].
///
/// [`Document::parse`] and [`Document::from_doc`] read one from a [`Doc`];
/// [`Document::to_doc`] and [`Document::render`] write it back into one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document<T> {
    /// The parsed frontmatter.
    pub frontmatter: T,
    /// The markdown body content.
    pub body: String,
    /// Frontmatter keys `T` does not declare, kept as their source text:
    /// the top-level ones, written back after `T`'s keys, and those inside a
    /// mapping `T` names in [`DeclaredKeys::nested`], written back into it.
    ///
    /// A document built in code starts with [`UnknownKeys::default()`].
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::document::{DeclaredKeys, Document};
    /// use serde::{Deserialize, Serialize};
    ///
    /// #[derive(Serialize, Deserialize)]
    /// #[serde(rename_all = "kebab-case")]
    /// enum Status {
    ///     Open,
    ///     InProgress,
    /// }
    ///
    /// #[derive(Serialize, Deserialize)]
    /// struct Note {
    ///     title: String,
    ///     status: Status,
    /// }
    ///
    /// impl DeclaredKeys for Note {
    ///     fn declared_keys() -> &'static [&'static str] {
    ///         rdm_kernel::frontmatter::struct_fields::<Self>()
    ///     }
    /// }
    ///
    /// let content = "---\ntitle: T\nstatus: open\nowner_tool: 1.10\n---\n\nBody.\n";
    /// let mut doc: Document<Note> = Document::parse(content).unwrap();
    /// assert!(!doc.unknown.is_empty());
    ///
    /// doc.frontmatter.status = Status::InProgress;
    /// let rendered = doc.render().unwrap();
    /// assert!(rendered.contains("status: in-progress\n"));
    /// assert!(rendered.contains("owner_tool: 1.10\n"));
    /// ```
    pub unknown: UnknownKeys,
}

impl<T> Document<T>
where
    T: DeserializeOwned + DeclaredKeys,
{
    /// Parses a markdown string with YAML frontmatter into a `Document`.
    ///
    /// Frontmatter keys `T` does not declare are kept in
    /// [`Document::unknown`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterMissing`] if the content lacks frontmatter
    /// delimiters, or [`Error::FrontmatterParse`] if the YAML cannot be
    /// deserialized into `T`. The reported line counts from the top of
    /// `content`; no document is named, because a bare string has none.
    pub fn parse(content: &str) -> Result<Self> {
        let (yaml, body) = markdown::split_frontmatter(content)?;
        let at_its_line = |err: FrontmatterError| {
            Error::FrontmatterParse(err.after_lines(lines_before(content, yaml)))
        };
        let (frontmatter, entries) =
            frontmatter::read_typed_with_entries::<T>(yaml).map_err(at_its_line)?;
        let doc = Doc::from_parts(entries, body.to_string());
        Self::view(frontmatter, doc, yaml).map_err(at_its_line)
    }

    /// Reads `doc` as a document of type `T`: `T` is read from the doc's
    /// entries, and the entries whose keys `T` does not declare are kept in
    /// [`Document::unknown`].
    ///
    /// For a document of every kind, reading the text into a [`Doc`] and
    /// that into a `Document` gives what [`Document::parse`] gives.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::doc::Doc;
    /// use rdm_core::document::{DeclaredKeys, Document};
    /// use serde::{Deserialize, Serialize};
    ///
    /// #[derive(Debug, PartialEq, Serialize, Deserialize)]
    /// #[serde(rename_all = "kebab-case")]
    /// enum Status {
    ///     Open,
    ///     InProgress,
    /// }
    ///
    /// #[derive(Serialize, Deserialize)]
    /// struct Note {
    ///     title: String,
    ///     status: Status,
    /// }
    ///
    /// impl DeclaredKeys for Note {
    ///     fn declared_keys() -> &'static [&'static str] {
    ///         rdm_kernel::frontmatter::struct_fields::<Self>()
    ///     }
    /// }
    ///
    /// let content = "---\ntitle: T\nstatus: open\nowner_tool: 1.10\n---\n\nBody.\n";
    /// let doc = Doc::parse(content).unwrap();
    /// let note: Document<Note> = Document::from_doc(doc).unwrap();
    /// assert_eq!(note.frontmatter.status, Status::Open);
    /// assert!(!note.unknown.is_empty());
    /// assert_eq!(note.to_doc().unwrap().render().unwrap(), content);
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterParse`] if the entries cannot be read as
    /// `T`, or if one refers by alias to an anchor no entry defines. The
    /// reported line counts from the top of the document as
    /// [`Doc::render`] writes it, its opening `---` included: for a doc read
    /// from a file in rdm's on-disk format, the line in that file.
    pub fn from_doc(doc: Doc) -> Result<Self> {
        let text = frontmatter::write_entries(doc.entries()).map_err(Error::FrontmatterParse)?;
        // The reader is handed a frontmatter without the line break before
        // its closing `---`, as `markdown::split_frontmatter` cuts it.
        let yaml = text.strip_suffix('\n').unwrap_or(&text);
        let frontmatter = frontmatter::from_frontmatter::<T>(yaml)
            .map_err(|err| Error::FrontmatterParse(err.after_lines(1)))?;
        Self::view(frontmatter, doc, yaml)
            .map_err(|err| Error::FrontmatterParse(err.after_lines(1)))
    }

    /// `frontmatter`, read from `doc`, with the doc's body and the keys `T`
    /// does not declare; `yaml` is the text of the doc's entries.
    fn view(frontmatter: T, doc: Doc, yaml: &str) -> std::result::Result<Self, FrontmatterError> {
        let (entries, body) = doc.into_parts();
        Ok(Document {
            frontmatter,
            body,
            unknown: UnknownKeys::read(yaml, &entries, T::declared_keys(), T::nested())?,
        })
    }
}

impl<T> Document<T>
where
    T: Serialize,
{
    /// Renders the document back to a markdown string with YAML frontmatter.
    ///
    /// The keys of [`Document::unknown`] follow `T`'s, each as it was read.
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterParse`] if the frontmatter cannot be
    /// serialized to YAML, or if an unknown key's value is an alias of an
    /// anchor on one of `T`'s keys, which rdm writes without its anchor.
    /// The same holds for an unknown key inside one of `T`'s values.
    pub fn render(&self) -> Result<String> {
        Ok(self.to_doc()?.render()?)
    }

    /// Writes the document into a [`Doc`]: `T`'s keys as rdm writes them,
    /// each unknown key nested in one of them back in the mapping it was
    /// read from, then the top-level entries of [`Document::unknown`] as
    /// they were read, then the body.
    ///
    /// # Errors
    ///
    /// Returns [`Error::FrontmatterParse`] if the frontmatter cannot be
    /// serialized to YAML as a mapping, or if a nested unknown key's value
    /// is an alias of an anchor that is not written before it.
    pub fn to_doc(&self) -> Result<Doc> {
        let declared =
            frontmatter::serialized_entries(&self.frontmatter).map_err(Error::FrontmatterParse)?;
        Ok(Doc::from_view(declared, &self.unknown, self.body.clone())?)
    }
}

/// Test support for keys rdm does not declare, shared by the tests of the
/// operations that rewrite a document.
#[cfg(test)]
pub(crate) mod unknown_keys_support {
    /// Top-level keys no frontmatter type declares, as another tool might
    /// write them.
    pub(crate) const BLOCK: &str =
        "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n";

    /// Canonical files of the project and the test fixture kind: what rdm
    /// itself writes.
    pub(crate) const CANONICAL: &[(&str, &str)] = &[
        (
            "project",
            "---\nname: p\ntitle: P\nsource:\n  repo: git@example.com:p.git\n  default_branch: main\n---\n",
        ),
        (
            "ticket",
            "---\nproject: p\ntitle: Fix bug\nstatus: open\npriority: high\ncreated: 2026-03-14\ntags:\n- data\n---\n\nDetails.\n",
        ),
    ];

    /// Where the frontmatter of `content` ends: the start of the line of its
    /// closing `---`.
    fn frontmatter_end(content: &str) -> usize {
        content[3..].find("\n---\n").unwrap() + 4
    }

    /// `content` with [`BLOCK`] added at the end of its frontmatter.
    pub(crate) fn with_unknown_keys(content: &str) -> String {
        let end = frontmatter_end(content);
        format!("{}{BLOCK}{}", &content[..end], &content[end..])
    }
}

#[cfg(test)]
mod tests {
    use super::unknown_keys_support::CANONICAL;
    use super::*;
    use crate::model::Priority;
    use crate::test_fixture::{Step, StepStatus, Ticket, TicketStatus};
    use jiff::civil::date;

    #[test]
    fn parse_render_round_trip() {
        let original = Document {
            frontmatter: Step {
                phase: 2,
                title: "Keeper service".to_string(),
                status: StepStatus::NotStarted,
                tags: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                blocked_reason: None,
            },
            body: "Body text.\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        let rendered = original.render().unwrap();
        let parsed: Document<Step> = Document::parse(&rendered).unwrap();
        assert_eq!(parsed.frontmatter, original.frontmatter);
        assert_eq!(parsed.body, original.body);
    }

    #[test]
    fn parse_missing_frontmatter() {
        let content = "No frontmatter here.";
        let result = Document::<Step>::parse(content);
        assert!(result.is_err());
    }

    // -- what today's writer emits, the reader gives back --

    /// Strings a YAML reader could take for something else: other types,
    /// syntax, indentation, line breaks. In the three tests of this section
    /// none is the last value of its document; the next section puts them
    /// there too.
    fn awkward_strings() -> Vec<String> {
        let mut strings: Vec<String> = [
            "",
            " ",
            "plain",
            // Other types' spellings.
            "yes",
            "No",
            "on",
            "OFF",
            "y",
            "n",
            "true",
            "False",
            "null",
            "~",
            "0",
            "-1",
            "123",
            "007",
            "0755",
            "0o17",
            "0x1F",
            "1_000",
            "1.0",
            ".5",
            "1e3",
            "1e999",
            "12345e6789012345678901234567890123456789",
            ".inf",
            "-.inf",
            ".nan",
            "12:30:45",
            "2026-03-13",
            "2026-03-13T10:00:00Z",
            "18446744073709551616",
            // Syntax.
            "- foo",
            "-",
            "---",
            "...",
            "a: b",
            "x:",
            "key: value # comment",
            "#hash",
            "@at",
            "`tick`",
            "!bang",
            "!!str x",
            "*star",
            "&amp",
            "%pct",
            "'single",
            "it's",
            "\"double",
            "a \"q\" b",
            "\\back",
            "?",
            "|",
            "> x",
            "[a]",
            "{a}",
            "a, b",
            "<<",
            // Whitespace and line breaks.
            " leading",
            "trailing ",
            "\ttab",
            "a\tb",
            "multi\nline",
            "multi\n\nline\n",
            "\nlead-nl",
            "trail-nl\n",
            "trail-nls\n\n",
            "  indented first\nsecond",
            "a\n  b\n c",
            "trailing space \nnext",
            "crlf\r\nline",
            "nel\u{85}x",
            "nul\u{0}x",
            // Text.
            "héllo",
            "日本語",
            "emoji 🎉",
            "naïve—dash",
            "## Acceptance Criteria",
            "```rust\nfn x() {}\n```",
            "rdm:phase/auth/phase-1-design",
            "http://x.y/z?a=b#c",
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        strings.push("word ".repeat(60));
        strings.push(format!("{}\n{}", "long ".repeat(40), "second ".repeat(40)));
        strings
    }

    /// Asserts that `doc`, written and read back, is the document written.
    fn assert_written_then_read<T>(doc: &Document<T>, what: &str)
    where
        T: Serialize + DeserializeOwned + DeclaredKeys + PartialEq + std::fmt::Debug,
    {
        let rendered = doc.render().unwrap();
        let read = Document::<T>::parse(&rendered)
            .unwrap_or_else(|err| panic!("{what}: {err}\n{rendered}"));
        assert_eq!(&read, doc, "{what}\n{rendered}");
    }

    #[test]
    fn a_ticket_with_awkward_strings_reads_back_as_written() {
        for s in awkward_strings() {
            let doc = Document {
                frontmatter: Ticket {
                    project: "p".to_string(),
                    title: s.clone(),
                    status: TicketStatus::Open,
                    priority: Priority::High,
                    created: date(2026, 3, 14),
                    tags: Some(vec![s.clone(), "z".to_string()]),
                    completed: None,
                    commit: Some("abc123".to_string()),
                    close_reason: None,
                },
                body: "Body.\n".to_string(),
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            };
            assert_written_then_read(&doc, &format!("ticket title and tag {s:?}"));
        }
    }

    // -- a document is read back whole, and written the same a second time --
    //
    // Each string goes in every string position of each kind of document,
    // the last one included: a string that ends its frontmatter is the one
    // whose final line break the reader could take for the text's own.

    /// [`awkward_strings`], and the strings that decide how a value is laid
    /// out or what happens to it at the end of the frontmatter.
    fn strings_for_every_position() -> Vec<String> {
        let mut strings = awkward_strings();
        strings.extend(
            [
                // One line break at the end, two, and nothing but line breaks.
                "a\n",
                "a\nb\n",
                "a\nb\n\n",
                "\n",
                "\n\n",
                // Lines that end in spaces and tabs.
                "a \nb",
                "a\nb ",
                "a\nb \n",
                "a\t\nb",
                "a\nb\t",
                "trail\t",
                // A multi-line string that starts with a space, a tab and a
                // line break.
                " a\nb",
                "\ta\nb",
                "\n\na",
                "a\r\nb\r\n",
                // Characters a block scalar cannot carry.
                "a\u{85}b",
                "a\nb\u{85}",
                "a\u{2028}b",
                "a\nb\u{2028}",
                "a\u{2028}\n",
                "a\u{2029}b",
                "\u{2029}",
                "\u{feff}a",
                "a\nb\u{feff}",
                // Quotes and backslashes.
                "'",
                "''",
                "\"",
                "\"a\"",
                "a'b\"c",
                "\\",
                "a\\nb",
                "C:\\x",
            ]
            .map(String::from),
        );
        strings.push("x".repeat(250));
        strings.push(format!("{}  {}", "a".repeat(120), "b".repeat(120)));
        strings
    }

    /// Asserts that `frontmatter`, written as a document, reads back as
    /// exactly what was written, and that what was read is written to the
    /// same bytes.
    fn assert_stable<T>(frontmatter: T, body: &str, what: &str)
    where
        T: Serialize + DeserializeOwned + DeclaredKeys + PartialEq + std::fmt::Debug,
    {
        let doc = Document {
            frontmatter,
            body: body.to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        let first = doc.render().unwrap();
        let read =
            Document::<T>::parse(&first).unwrap_or_else(|err| panic!("{what}: {err}\n{first}"));
        assert_eq!(read, doc, "{what}\n{first}");
        let second = read.render().unwrap();
        assert_eq!(second, first, "{what}: written a second time");
    }

    #[test]
    fn a_ticket_is_read_back_whole_and_written_the_same_twice() {
        for s in strings_for_every_position() {
            // `close_reason` is the last value.
            let ticket = Ticket {
                project: "p".to_string(),
                title: s.clone(),
                status: TicketStatus::WontFix,
                priority: Priority::High,
                created: date(2026, 3, 14),
                tags: Some(vec![s.clone()]),
                completed: None,
                commit: Some(s.clone()),
                close_reason: Some(s.clone()),
            };
            assert_stable(ticket, "Body.\n", &format!("ticket {s:?}"));
        }
    }

    #[test]
    fn a_project_is_read_back_whole_and_written_the_same_twice() {
        use crate::model::{Project, Source};

        for s in strings_for_every_position() {
            // `default_branch` is the last value.
            let project = Project {
                name: "p".to_string(),
                title: s.clone(),
                source: Some(Source {
                    repo: s.clone(),
                    default_branch: Some(s.clone()),
                }),
            };
            assert_stable(project, "", &format!("project {s:?}"));
        }
    }

    // -- a document with no unknown keys is written as before --
    //
    // Pinned against the writer as it stood before unknown keys were kept:
    // each input is read and written once, and the text written must be
    // exactly the one given.

    /// `content` read as a `T` and written back.
    fn rewritten<T>(content: &str) -> String
    where
        T: Serialize + DeserializeOwned + DeclaredKeys,
    {
        Document::<T>::parse(content)
            .unwrap_or_else(|err| panic!("{err}\n{content}"))
            .render()
            .unwrap()
    }

    /// `content`, a document of `kind`, read and written back.
    fn rewritten_as(kind: &str, content: &str) -> String {
        use crate::model::Project;
        match kind {
            "project" => rewritten::<Project>(content),
            "ticket" => rewritten::<Ticket>(content),
            other => panic!("no such kind {other}"),
        }
    }

    #[test]
    fn a_canonical_document_without_unknown_keys_is_written_byte_for_byte() {
        for (kind, content) in CANONICAL {
            assert_eq!(&rewritten_as(kind, content), content, "{kind}");
        }
    }

    #[test]
    fn a_document_without_unknown_keys_is_written_as_before() {
        // Keys out of order, single-quoted strings, flow lists, explicit
        // nulls, and a block scalar ending the frontmatter with and without
        // the empty line after it.
        let cases: &[(&str, &str, &str)] = &[(
            "project",
            "---\ntitle: 'P'\nname: p\n---\n\nBody.\n",
            "---\nname: p\ntitle: P\n---\n\nBody.\n",
        )];
        for (kind, content, expected) in cases {
            assert_eq!(&rewritten_as(kind, content), expected, "{kind}");
        }
    }

    // -- keys rdm does not declare are kept through a rewrite --

    /// `content`, a document rdm wrote, with `block` added at the end of its
    /// frontmatter.
    fn with_block(content: &str, block: &str) -> String {
        let close = content[3..].find("\n---\n").unwrap() + 4;
        format!("{}{block}{}", &content[..close], &content[close..])
    }

    /// The frontmatter of `content` as the reader reads it.
    fn frontmatter_value(content: &str) -> serde_json::Value {
        let (yaml, _) = markdown::split_frontmatter(content).unwrap();
        frontmatter::from_frontmatter(yaml).unwrap()
    }

    /// Every value of the AC fixture, one top-level key each, in a form
    /// another tool might have written: numbers and words a YAML reader
    /// would retype, quoting, a flow list and a block mapping with a block
    /// scalar ending the frontmatter.
    const UNKNOWN_BLOCK: &str = "ver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\n\
        when: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\n\
        meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n";

    fn task_document() -> Document<Ticket> {
        Document {
            frontmatter: Ticket {
                project: "p".to_string(),
                title: "Fix bug".to_string(),
                status: TicketStatus::Open,
                priority: Priority::High,
                created: date(2026, 3, 14),
                tags: Some(vec!["data".to_string()]),
                completed: None,
                commit: None,
                close_reason: None,
            },
            body: "Details.\n".to_string(),
            unknown: UnknownKeys::default(),
        }
    }

    #[test]
    fn an_unknown_value_is_written_back_as_its_source_text() {
        let declared = task_document();
        let content = with_block(&declared.render().unwrap(), UNKNOWN_BLOCK);
        let mut doc = Document::<Ticket>::parse(&content).unwrap();
        assert_eq!(doc.frontmatter, declared.frontmatter);
        assert!(!doc.unknown.is_empty());

        doc.frontmatter.status = TicketStatus::InProgress;
        let mutated = Document {
            unknown: UnknownKeys::default(),
            ..doc.clone()
        };
        assert_eq!(
            doc.render().unwrap(),
            with_block(&mutated.render().unwrap(), UNKNOWN_BLOCK)
        );
    }

    #[test]
    fn each_unknown_spelling_alone_is_written_back_as_its_source_text() {
        let declared = task_document().render().unwrap();
        for entry in [
            "ver: 1.10\n",
            "sci: 1e3\n",
            "sha_like: 0123456\n",
            "flag: yes\n",
            "when: 2026-03-14\n",
            "dq: \"quoted: string\"\n",
            "sq: 'it''s quoted'\n",
            "pair: [x, y]\n",
            "meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n",
        ] {
            let content = with_block(&declared, entry);
            let doc = Document::<Ticket>::parse(&content).unwrap();
            assert_eq!(doc.render().unwrap(), content, "{entry:?}");
        }
    }

    /// Writes `full`, a frontmatter with every field set, with
    /// [`UNKNOWN_BLOCK`] added, reads it, changes a declared field with
    /// `mutate` and writes it again: the declared keys are written as rdm
    /// writes them, and the block follows them unchanged.
    fn assert_unknown_kept_through_a_rewrite<T>(full: T, mutate: impl FnOnce(&mut T), what: &str)
    where
        T: Serialize + DeserializeOwned + DeclaredKeys + Clone + PartialEq + std::fmt::Debug,
    {
        let block = "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1, 0123]\n";
        let declared = Document {
            frontmatter: full,
            body: "Body.\n".to_string(),
            unknown: UnknownKeys::default(),
        };
        let content = with_block(&declared.render().unwrap(), block);
        let mut doc = Document::<T>::parse(&content).unwrap_or_else(|err| panic!("{what}: {err}"));
        assert_eq!(doc.frontmatter, declared.frontmatter, "{what}");

        mutate(&mut doc.frontmatter);
        assert_ne!(doc.frontmatter, declared.frontmatter, "{what}");
        let rendered = doc.render().unwrap();
        let mutated = Document {
            frontmatter: doc.frontmatter.clone(),
            body: doc.body.clone(),
            unknown: UnknownKeys::default(),
        };
        assert_eq!(
            rendered,
            with_block(&mutated.render().unwrap(), block),
            "{what}"
        );
        let reread = Document::<T>::parse(&rendered).unwrap_or_else(|err| panic!("{what}: {err}"));
        assert_eq!(reread.frontmatter, doc.frontmatter, "{what}");
        assert_eq!(reread.render().unwrap(), rendered, "{what}");
    }

    /// The project frontmatter, with every field set.
    struct FullFixtures {
        project: crate::model::Project,
    }

    /// The fully populated fixture of every kind.
    fn full_fixtures() -> FullFixtures {
        use crate::model::{Project, Source};

        let s = || "s".to_string();
        let project = Project {
            name: "p".to_string(),
            title: s(),
            source: Some(Source {
                repo: s(),
                default_branch: Some(s()),
            }),
        };
        FullFixtures { project }
    }

    #[test]
    fn an_unknown_key_is_kept_through_a_rewrite_for_every_kind() {
        let FullFixtures { project } = full_fixtures();
        assert_unknown_kept_through_a_rewrite(project, |p| p.title = "New".to_string(), "project");
    }

    // -- what every kind is written as --
    //
    // Pinned before documents were read and written through the generic
    // `Doc`: each text expected here is what rdm wrote before that change.

    /// `full` with the body `Body.\n`, written; when `block` is not empty,
    /// that text read back with `block` added at the end of its frontmatter
    /// and written again.
    fn written_with_block<T>(full: &T, block: &str) -> String
    where
        T: Serialize + DeserializeOwned + DeclaredKeys + Clone,
    {
        let plain = Document {
            frontmatter: full.clone(),
            body: "Body.\n".to_string(),
            unknown: UnknownKeys::default(),
        }
        .render()
        .unwrap();
        if block.is_empty() {
            return plain;
        }
        Document::<T>::parse(&with_block(&plain, block))
            .unwrap()
            .render()
            .unwrap()
    }

    /// The cases of one kind: written as it is, with [`UNKNOWN_BLOCK`], with
    /// an unknown `|` and `|-` block scalar last, and — when `set_last`
    /// gives the kind a string as its last value — with a declared `|`,
    /// `|-` and `|+` block scalar last.
    fn rendering_cases_of<T>(
        cases: &mut Vec<(String, String)>,
        kind: &str,
        full: &T,
        set_last: Option<fn(&mut T, String)>,
    ) where
        T: Serialize + DeserializeOwned + DeclaredKeys + Clone,
    {
        for (case, block) in [
            ("as it is", ""),
            ("with the unknown block", UNKNOWN_BLOCK),
            ("with an unknown | last", "note: |\n  two\n  lines\n"),
            ("with an unknown |- last", "note: |-\n  two\n  lines\n"),
        ] {
            cases.push((format!("{kind} {case}"), written_with_block(full, block)));
        }
        let Some(set_last) = set_last else {
            return;
        };
        for (header, value) in [("|", "a\nb\n"), ("|-", "a\nb"), ("|+", "a\nb\n\n")] {
            let mut full = full.clone();
            set_last(&mut full, value.to_string());
            cases.push((
                format!("{kind} with a declared {header} last"),
                written_with_block(&full, ""),
            ));
        }
    }

    /// Every case of every kind, named.
    fn rendering_cases() -> Vec<(String, String)> {
        let FullFixtures { project } = full_fixtures();
        let mut cases = Vec::new();
        rendering_cases_of(
            &mut cases,
            "project",
            &project,
            Some(|p, v| p.source.as_mut().unwrap().default_branch = Some(v)),
        );
        cases
    }

    /// What each of [`rendering_cases`] was written as before the generic
    /// `Doc`, in the same order.
    const RENDERED: &[(&str, &str)] = &[
        (
            "project as it is",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: s\n---\n\nBody.\n",
        ),
        (
            "project with the unknown block",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: s\nver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\ndq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n---\n\nBody.\n",
        ),
        (
            "project with an unknown | last",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: s\nnote: |\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "project with an unknown |- last",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: s\nnote: |-\n  two\n  lines\n---\n\nBody.\n",
        ),
        (
            "project with a declared | last",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: |\n    a\n    b\n\n---\n\nBody.\n",
        ),
        (
            "project with a declared |- last",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: |-\n    a\n    b\n---\n\nBody.\n",
        ),
        (
            "project with a declared |+ last",
            "---\nname: p\ntitle: s\nsource:\n  repo: s\n  default_branch: |+\n    a\n    b\n\n\n---\n\nBody.\n",
        ),
    ];

    #[test]
    fn rendering_is_unchanged_for_every_kind_and_every_last_value_shape() {
        let cases = rendering_cases();
        assert_eq!(cases.len(), RENDERED.len());
        for ((name, written), (expected_name, expected)) in cases.iter().zip(RENDERED) {
            assert_eq!(name, expected_name);
            assert_eq!(written, expected, "{name}");
        }
    }

    #[test]
    fn a_type_error_before_a_syntax_error_is_reported_as_before() {
        let content = "---\nproject: p\ntitle: T\nstatus: bogus\npriority: high\n\
                       created: 2026-03-14\nbroken: [unclosed\n---\n\nBody.\n";
        let Err(Error::FrontmatterParse(err)) = Document::<Ticket>::parse(content) else {
            panic!("expected a FrontmatterParse error");
        };
        assert_eq!(
            err.problem(),
            "unknown variant `bogus`, expected one of `open`, `in-progress`, `needs-review`, \
             `reviewed`, `done`, `blocked`, `wont-fix`"
        );
        assert_eq!((err.line(), err.column()), (Some(4), Some(9)));
        assert_eq!(err.document(), None);
    }

    // -- every typed model is a view over a generic document --

    /// `full`, with [`UNKNOWN_BLOCK`] in its unknown keys, converts to a
    /// [`Doc`] and back with nothing lost.
    fn assert_converts_without_loss<T>(full: T, what: &str)
    where
        T: Serialize + DeserializeOwned + DeclaredKeys + Clone + PartialEq + std::fmt::Debug,
    {
        let plain = Document {
            frontmatter: full,
            body: "Body.\n".to_string(),
            unknown: UnknownKeys::default(),
        };
        let doc = Document::<T>::parse(&with_block(&plain.render().unwrap(), UNKNOWN_BLOCK))
            .unwrap_or_else(|err| panic!("{what}: {err}"));
        assert!(!doc.unknown.is_empty(), "{what}");
        let back = Document::<T>::from_doc(doc.to_doc().unwrap())
            .unwrap_or_else(|err| panic!("{what}: {err}"));
        assert_eq!(back, doc, "{what}");
    }

    #[test]
    fn every_kind_converts_to_a_doc_and_back_without_loss() {
        let FullFixtures { project } = full_fixtures();
        assert_converts_without_loss(project, "project");
    }

    /// `content` read as a `T` from a [`Doc`] writes the same document, and
    /// reading it that way gives what [`Document::parse`] gives.
    fn assert_viewed_through_a_doc<T>(content: &str, what: &str)
    where
        T: Serialize + DeserializeOwned + DeclaredKeys + PartialEq + std::fmt::Debug,
    {
        let read = Doc::parse(content).unwrap_or_else(|err| panic!("{what}: {err}"));
        let viewed =
            Document::<T>::from_doc(read.clone()).unwrap_or_else(|err| panic!("{what}: {err}"));
        assert_eq!(
            viewed,
            Document::<T>::parse(content).unwrap(),
            "{what}: parse is from_doc of Doc::parse"
        );
        let written = viewed.to_doc().unwrap();
        assert_eq!(written.render().unwrap(), content, "{what}");
        for key in ["other_tool", "meta"] {
            if read.entry(key).is_some() {
                assert_eq!(written.entry(key), read.entry(key), "{what}: {key}");
            }
        }
    }

    /// [`assert_viewed_through_a_doc`] for `content`, a document of `kind`.
    fn assert_viewed_through_a_doc_as(kind: &str, content: &str, what: &str) {
        use crate::model::Project;
        match kind {
            "project" => assert_viewed_through_a_doc::<Project>(content, what),
            "ticket" => assert_viewed_through_a_doc::<Ticket>(content, what),
            other => panic!("no such kind {other}"),
        }
    }

    /// `content`, a canonical document, with
    /// [`unknown_keys_support::BLOCK`] after its keys, as rdm writes it: a
    /// block scalar that ended the frontmatter no longer does, so the empty
    /// line after it goes.
    fn with_unknown_keys_as_written(content: &str) -> String {
        let close = content[3..].find("\n---\n").unwrap() + 4;
        let head = &content[..close];
        let head = head
            .strip_suffix('\n')
            .filter(|head| head.ends_with('\n'))
            .unwrap_or(head);
        format!("{head}{}{}", unknown_keys_support::BLOCK, &content[close..])
    }

    #[test]
    fn every_kind_read_from_a_doc_writes_the_same_doc() {
        for (kind, content) in CANONICAL {
            let with_keys = with_unknown_keys_as_written(content);
            let read = Doc::parse(&with_keys).unwrap();
            assert!(read.entry("other_tool").is_some(), "{kind}");
            assert!(read.entry("meta").is_some(), "{kind}");
            assert_viewed_through_a_doc_as(kind, &with_keys, &format!("{kind} with unknown keys"));
        }
    }

    #[test]
    fn parse_is_from_doc_of_doc_parse() {
        for (kind, content) in CANONICAL {
            assert_viewed_through_a_doc_as(kind, content, kind);
        }
        // A block scalar running into the closing delimiter is read one
        // line break short both ways.
        let task = CANONICAL
            .iter()
            .find(|(kind, _)| *kind == "ticket")
            .unwrap()
            .1;
        for block in ["close_reason: |\n  done\n", "note: |\n  two\n  lines\n"] {
            let content = with_block(task, block);
            assert_eq!(
                Document::<Ticket>::from_doc(Doc::parse(&content).unwrap()).unwrap(),
                Document::<Ticket>::parse(&content).unwrap(),
                "{block:?}"
            );
        }
    }

    #[test]
    fn from_doc_reports_a_type_error_with_its_line() {
        let content = "---\nproject: p\ntitle: T\nstatus: bogus\npriority: high\n\
                       created: 2026-03-14\n---\n\nBody.\n";
        let Err(Error::FrontmatterParse(parsed)) = Document::<Ticket>::parse(content) else {
            panic!("expected a FrontmatterParse error from parse");
        };
        let Err(Error::FrontmatterParse(viewed)) =
            Document::<Ticket>::from_doc(Doc::parse(content).unwrap())
        else {
            panic!("expected a FrontmatterParse error from from_doc");
        };
        assert_eq!(viewed.problem(), parsed.problem());
        assert_eq!(viewed.line(), parsed.line());
        assert_eq!(viewed.column(), parsed.column());
    }

    #[test]
    fn a_doc_viewed_as_another_kind_keeps_what_that_kind_does_not_declare() {
        let content = "---\nphase: 1\nproject: p\ntitle: T\nstatus: in-progress\n\
                       priority: high\ncreated: 2026-03-14\nother_tool: 1.10\n---\n\nBody.\n";
        let doc = Doc::parse(content).unwrap();
        let ticket = Document::<Ticket>::from_doc(doc.clone()).unwrap();
        let step = Document::<Step>::from_doc(doc).unwrap();
        assert_eq!(step.frontmatter.phase, 1);
        assert_eq!(step.frontmatter.status, StepStatus::InProgress);

        // The ticket-only keys, and the one neither kind declares, are kept
        // as they were read.
        let written = step.to_doc().unwrap();
        let unknown: std::collections::BTreeSet<&str> = written
            .keys()
            .filter(|key| !Step::declared_keys().contains(key))
            .collect();
        assert_eq!(
            unknown,
            ["created", "other_tool", "priority", "project"].into()
        );
        for (key, text) in [
            ("project", "project: p"),
            ("priority", "priority: high"),
            ("created", "created: 2026-03-14"),
            ("other_tool", "other_tool: 1.10"),
        ] {
            assert_eq!(written.entry(key), Some(text), "{key}");
        }

        // What neither kind declares is what each keeps of the other.
        assert_eq!(
            step.unknown.undeclared_by(Ticket::declared_keys()),
            ticket.unknown.undeclared_by(Step::declared_keys())
        );
    }

    #[test]
    fn unknown_keys_keep_their_relative_order() {
        let content = "---\nzeta: 1\nproject: p\ntitle: T\nalpha: [b, a]\nstatus: open\n\
                       priority: high\ncreated: 2026-03-14\nmid:\n  k: v\n---\n\nBody.\n";
        let mut doc = Document::<Ticket>::parse(content).unwrap();
        doc.frontmatter.status = TicketStatus::InProgress;
        assert_eq!(
            doc.render().unwrap(),
            "---\nproject: p\ntitle: T\nstatus: in-progress\npriority: high\n\
             created: 2026-03-14\nzeta: 1\nalpha: [b, a]\nmid:\n  k: v\n---\n\nBody.\n"
        );
    }

    #[test]
    fn unknown_keys_move_after_the_declared_keys_once() {
        let content = "---\nzeta: 1\nproject: p\ntitle: T\nalpha: [b, a]\nstatus: open\n\
                       priority: high\ncreated: 2026-03-14\nmid:\n  k: v\n---\n\nBody.\n";
        let first = Document::<Ticket>::parse(content)
            .unwrap()
            .render()
            .unwrap();
        assert_ne!(first, content);
        let second = Document::<Ticket>::parse(&first).unwrap().render().unwrap();
        assert_eq!(second, first);
    }

    #[test]
    fn an_unknown_block_scalar_last_in_the_frontmatter_keeps_its_value() {
        let declared = task_document().render().unwrap();
        for block in [
            "note: |\n  two\n  lines\n",
            "note: |-\n  two\n  lines\n",
            "note: |+\n  two\n  lines\n",
            "note: |\n  two\n  lines\n\n",
            "note: |+\n  two\n  lines\n\n\n",
            "meta:\n  note: >\n    folded\n    text\n",
            // Not last: the declared keys are not either.
            "note: |\n  two\n  lines\nafter: 1\n",
        ] {
            let content = with_block(&declared, block);
            let mut doc = Document::<Ticket>::parse(&content).unwrap();
            doc.frontmatter.status = TicketStatus::Done;
            let first = doc.render().unwrap();
            let mut expected = frontmatter_value(&content);
            expected["status"] = serde_json::json!("done");
            assert_eq!(frontmatter_value(&first), expected, "{block:?}\n{first}");
            let second = Document::<Ticket>::parse(&first).unwrap().render().unwrap();
            assert_eq!(second, first, "{block:?}");
        }
    }

    #[test]
    fn an_unknown_block_scalar_before_the_end_keeps_its_value() {
        // Read in the middle of the frontmatter, it ends the text written.
        for header in ["|", "|-", "|+"] {
            let content = format!(
                "---\nnote: {header}\n  two\n  lines\n\nproject: p\ntitle: T\nstatus: open\n\
                 priority: high\ncreated: 2026-03-14\n---\n\nBody.\n"
            );
            let doc = Document::<Ticket>::parse(&content).unwrap();
            let written = doc.render().unwrap();
            assert_eq!(
                frontmatter_value(&written),
                frontmatter_value(&content),
                "{header}\n{written}"
            );
            let again = Document::<Ticket>::parse(&written)
                .unwrap()
                .render()
                .unwrap();
            assert_eq!(again, written, "{header}");
        }
    }

    #[test]
    fn an_unknown_key_with_no_value_is_kept() {
        let content = with_block(&task_document().render().unwrap(), "foo:\nbar:   \n");
        let written = Document::<Ticket>::parse(&content)
            .unwrap()
            .render()
            .unwrap();
        assert_eq!(
            written,
            with_block(&task_document().render().unwrap(), "foo:\nbar:\n")
        );
        assert_eq!(frontmatter_value(&written)["foo"], serde_json::Value::Null);
    }

    #[test]
    fn an_unknown_value_rdm_quotes_to_read_is_kept_bare() {
        let block = "hex: 0X1F\nlimit: .inf\nhuge: 1e999\nnan: -.nan\n";
        let content = with_block(&task_document().render().unwrap(), block);
        let written = Document::<Ticket>::parse(&content)
            .unwrap()
            .render()
            .unwrap();
        assert_eq!(written, content);
    }

    #[test]
    fn a_tagged_or_anchored_unknown_value_is_kept() {
        let block = "tagged: !!str 1.10\n!!str key: v\na: &x [p, q]\nb: *x\n&k c: *k\n";
        let content = with_block(&task_document().render().unwrap(), block);
        let doc = Document::<Ticket>::parse(&content).unwrap();
        let written = doc.render().unwrap();
        assert_eq!(written, content);
        let value = frontmatter_value(&written);
        assert_eq!(value["tagged"], serde_json::json!("1.10"));
        assert_eq!(value["b"], serde_json::json!(["p", "q"]));
        assert_eq!(value["c"], serde_json::json!("c"));
    }

    #[test]
    fn a_repeated_unknown_key_and_a_merge_key_are_each_kept() {
        let block = "dup: 1\n<<: {x: 1}\ndup: 2\n";
        let content = with_block(&task_document().render().unwrap(), block);
        let written = Document::<Ticket>::parse(&content)
            .unwrap()
            .render()
            .unwrap();
        assert_eq!(written, content);
    }

    #[test]
    fn a_crlf_document_keeps_its_unknown_keys() {
        let content = "---\r\nproject: p\r\nver: 1.10\r\ntitle: T\r\nstatus: open\r\n\
                       meta:\r\n  owner: x\r\n  note: |\r\n    two\r\n    lines\r\n\
                       priority: high\r\ncreated: 2026-03-14\r\nlast: |\r\n  end\r\n---\r\n\r\nBody.\r\n";
        let doc = Document::<Ticket>::parse(content).unwrap();
        let written = doc.render().unwrap();
        assert!(
            !written[..written.find("\n---\n").unwrap()].contains('\r'),
            "{written:?}"
        );
        assert_eq!(
            frontmatter_value(&written),
            frontmatter_value(content),
            "{written}"
        );
        assert_eq!(
            Document::<Ticket>::parse(&written)
                .unwrap()
                .render()
                .unwrap(),
            written
        );
    }

    #[test]
    fn an_unknown_value_aliasing_a_declared_anchor_is_refused_on_write() {
        let content = "---\nproject: p\ntitle: &t T\nstatus: open\npriority: high\n\
                       created: 2026-03-14\ncopy: *t\n---\n\nBody.\n";
        let doc = Document::<Ticket>::parse(content).unwrap();
        assert_eq!(doc.frontmatter.title, "T");
        let Err(Error::FrontmatterParse(err)) = doc.render() else {
            panic!("expected a FrontmatterParse error");
        };
        assert!(err.problem().contains("`copy`"), "{err}");
        assert!(err.problem().contains("`*t`"), "{err}");
    }

    #[test]
    fn an_unknown_mapping_in_an_indented_frontmatter_is_kept() {
        let content = "---\n  project: p\n  title: T\n  meta:\n    owner: x\n    ids: [1.10]\n\
                       \x20 status: open\n  priority: high\n  created: 2026-03-14\n  tail: 0123\n\
                       ---\n\nBody.\n";
        let doc = Document::<Ticket>::parse(content).unwrap();
        let written = doc.render().unwrap();
        assert_eq!(
            written,
            "---\nproject: p\ntitle: T\nstatus: open\npriority: high\ncreated: 2026-03-14\n\
             meta:\n  owner: x\n  ids: [1.10]\ntail: 0123\n---\n\nBody.\n"
        );
        assert_eq!(frontmatter_value(&written), frontmatter_value(content));
    }

    #[test]
    fn an_unknown_block_scalar_in_an_indented_frontmatter_keeps_its_value() {
        // Each entry as written at the frontmatter's indentation of two.
        let entries = [
            "  note: |+\n    a\n    b\n",
            "  note: |+\n    a\n    b\n\n",
            "  note: |+\n    a\n  \n",
            "  note: |1\n     x\n",
            "  note: |+1\n     x\n\n",
            "  note: |\n    a\n    b\n",
            "  note: |-\n    a\n    b\n",
            "  note: >\n    a\n    b\n",
            "  meta:\n    note: |+\n      a\n",
        ];
        for entry in entries {
            // In the middle of the frontmatter, and ending it.
            for content in [
                format!(
                    "---\n  project: p\n  title: T\n{entry}  status: open\n  priority: high\n\
                     \x20 created: 2026-03-14\n---\n\nBody.\n"
                ),
                format!(
                    "---\n  project: p\n  title: T\n  status: open\n  priority: high\n\
                     \x20 created: 2026-03-14\n{entry}---\n\nBody.\n"
                ),
            ] {
                let mut doc = Document::<Ticket>::parse(&content).unwrap();
                doc.frontmatter.status = TicketStatus::InProgress;
                let first = doc.render().unwrap();
                let mut expected = frontmatter_value(&content);
                expected["status"] = serde_json::json!("in-progress");
                assert_eq!(frontmatter_value(&first), expected, "{content}\n{first}");
                let second = Document::<Ticket>::parse(&first).unwrap().render().unwrap();
                assert_eq!(second, first, "{content}");
            }
        }
    }

    #[test]
    fn an_unknown_block_scalar_in_an_indented_frontmatter_is_its_source_text_outdented() {
        let content = "---\n  project: p\n  title: T\n  note: |+\n    a\n    b\n\n  status: open\n\
                       \x20 priority: high\n  created: 2026-03-14\n---\n\nBody.\n";
        let written = Document::<Ticket>::parse(content)
            .unwrap()
            .render()
            .unwrap();
        assert_eq!(
            written,
            "---\nproject: p\ntitle: T\nstatus: open\npriority: high\ncreated: 2026-03-14\n\
             note: |+\n  a\n  b\n\n\n---\n\nBody.\n"
        );
    }

    #[test]
    fn an_unknown_key_in_a_flow_frontmatter_is_kept() {
        let content = "---\n{project: p, title: T, ver: 1.10, status: open, priority: high,\n\
                       created: 2026-03-14, pair: [x, y]}\n---\n\nBody.\n";
        let written = Document::<Ticket>::parse(content)
            .unwrap()
            .render()
            .unwrap();
        assert_eq!(
            written,
            "---\nproject: p\ntitle: T\nstatus: open\npriority: high\ncreated: 2026-03-14\n\
             ver: 1.10\npair: [x, y]\n---\n\nBody.\n"
        );
    }

    // -- keys rdm does not declare inside one of its own values --

    #[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
    struct Item {
        id: u32,
        text: String,
    }

    /// A frontmatter type holding a mapping and a list of mappings.
    #[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
    struct Ledger {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<Item>,
        items: Vec<Item>,
    }

    impl DeclaredKeys for Ledger {
        fn declared_keys() -> &'static [&'static str] {
            frontmatter::struct_fields::<Self>()
        }

        fn nested() -> &'static [Nested] {
            use rdm_kernel::frontmatter::{NestedKeys, Same};
            const fn item(key: &'static str) -> Nested {
                Nested {
                    key,
                    keys: NestedKeys::Struct(frontmatter::struct_fields::<Item>),
                    same: Same::Keys(&["id"]),
                    nested: &[],
                }
            }
            const { &[item("owner"), item("items")] }
        }
    }

    fn item(id: u32, text: &str) -> Item {
        Item {
            id,
            text: text.to_string(),
        }
    }

    #[test]
    fn a_nested_unknown_key_is_written_back_as_spelled() {
        for extra in [
            "ver: 1.10",
            "sha_like: 0123",
            "flag: yes",
            "pair: [x, 0123]",
            "sq: 'it''s quoted'",
            "none:",
            "meta:\n  owner: other-tool # of the item\n  ids:\n  - 1.10\n\n  # not a key\n  last: x",
            "note: |\n  two\n\n  lines",
            "note: |-\n  two\n  lines",
            "note: |\n  two\n  lines\n",
            "note: |+\n  two\n  lines\n\n",
            "ver: 1.10\ndup: 1\ndup: 2",
        ] {
            // At the items' indentation; an empty line has none.
            let nested = extra
                .split('\n')
                .map(|line| if line.is_empty() { "" } else { "  " }.to_string() + line)
                .collect::<Vec<_>>()
                .join("\n");
            // In the last item, ending the frontmatter, and before it.
            for content in [
                format!("---\ntitle: T\nitems:\n- id: 1\n  text: a\n{nested}\n---\n\nBody.\n"),
                format!(
                    "---\ntitle: T\nowner:\n  id: 9\n  text: a\n{}\nitems: []\n---\n\nBody.\n",
                    nested.trim_end()
                ),
            ] {
                let mut doc = Document::<Ledger>::parse(&content).unwrap();
                assert!(!doc.unknown.is_empty());
                assert_eq!(doc.render().unwrap(), content, "{extra:?}");
                let viewed = Document::<Ledger>::from_doc(Doc::parse(&content).unwrap()).unwrap();
                assert_eq!(viewed, doc, "{extra:?}");
                assert_eq!(viewed.render().unwrap(), content, "{extra:?}");

                doc.frontmatter.title = "New".to_string();
                assert_eq!(
                    doc.render().unwrap(),
                    content.replace("title: T", "title: New"),
                    "{extra:?}"
                );
            }
        }
    }

    #[test]
    fn nested_keys_follow_their_item_across_a_mutation() {
        let content = "---\ntitle: T\nitems:\n- id: 1\n  text: a\n  x: one\n- id: 2\n  text: b\n  \
                       x: two\n- id: 2\n  text: c\n  x: again\n---\n\nBody.\n";
        let read = Document::<Ledger>::parse(content).unwrap();
        let written = |items: Vec<Item>| {
            let mut doc = read.clone();
            doc.frontmatter.items = items;
            let text = doc.render().unwrap();
            text["---\ntitle: T\nitems:".len()..text.find("---\n\nBody").unwrap()].to_string()
        };
        // Changed in place, with one put in front.
        assert_eq!(
            written(vec![
                item(3, "new"),
                item(1, "a2"),
                item(2, "b"),
                item(2, "c")
            ]),
            "\n- id: 3\n  text: new\n- id: 1\n  text: a2\n  x: one\n- id: 2\n  text: b\n  x: two\n\
             - id: 2\n  text: c\n  x: again\n"
        );
        // Reordered, and the second of the two alike gone.
        assert_eq!(
            written(vec![item(2, "b"), item(1, "a")]),
            "\n- id: 2\n  text: b\n  x: two\n- id: 1\n  text: a\n  x: one\n"
        );
        assert_eq!(written(vec![item(4, "z")]), "\n- id: 4\n  text: z\n");
        assert_eq!(written(Vec::new()), " []\n");
    }

    #[test]
    fn a_nested_alias_to_a_declared_anchor_is_refused() {
        let content = "---\ntitle: &t T\nitems:\n- id: 1\n  text: a\n  copy: *t\n---\n\nBody.\n";
        let doc = Document::<Ledger>::parse(content).unwrap();
        let Err(Error::FrontmatterParse(err)) = doc.render() else {
            panic!("expected a FrontmatterParse error");
        };
        assert!(err.problem().contains("`copy`"), "{err}");
        assert!(err.problem().contains("`*t`"), "{err}");
    }

    #[test]
    fn nested_keys_do_not_carry_over_to_another_type() {
        let content = "---\ntitle: T\nitems:\n- id: 1\n  text: a\n  x: 1\nother: 2\n---\n";
        let read = Document::<Ledger>::parse(content).unwrap();
        let carried = read.unknown.undeclared_by(&["title"]);
        assert_eq!(
            carried,
            UnknownKeys::undeclared_in(Doc::parse("---\nother: 2\n---\n").unwrap().entries(), &[])
        );
    }

    // -- every canonical document renders back from a `Doc` --

    /// `content` read into a [`Doc`] and rendered back.
    fn rendered_back(content: &str) -> String {
        Doc::parse(content)
            .unwrap_or_else(|err| panic!("{err}\n{content}"))
            .render()
            .unwrap_or_else(|err| panic!("{err}\n{content}"))
    }

    #[test]
    fn the_canonical_document_of_every_kind_renders_back_byte_for_byte() {
        for (kind, content) in CANONICAL {
            assert_eq!(&rendered_back(content), content, "{kind}");
            let with_block = unknown_keys_support::with_unknown_keys(content);
            assert!(with_block.contains(unknown_keys_support::BLOCK), "{kind}");
            assert_eq!(
                rendered_back(&with_block),
                with_block,
                "{kind} with unknown keys"
            );
        }
    }

    #[test]
    fn every_unknown_spelling_renders_back_byte_for_byte() {
        let task = CANONICAL
            .iter()
            .find(|(kind, _)| *kind == "ticket")
            .map(|(_, content)| *content)
            .unwrap();
        let close = task[3..].find("\n---\n").unwrap() + 4;
        for block in [
            "ver: 1.10\n",
            "sci: 1e3\n",
            "sha_like: 0123456\n",
            "flag: yes\n",
            "when: 2026-03-14\n",
            "dq: \"quoted: string\"\n",
            "sq: 'it''s quoted'\n",
            "pair: [x, y]\n",
            "meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n",
            // A repeated key, a merge key, an anchor and an alias to it,
            // and an empty value.
            "dup: 1\n<<: {x: 1}\ndup: 2\n",
            "base: &b [p, q]\ncopy: *b\n",
            "empty:\n",
            // A block scalar last, running into the closing delimiter, and
            // followed by the empty line rdm writes after one.
            "note: |\n  two\n  lines\n",
            "note: |-\n  two\n  lines\n",
            "note: |\n  two\n  lines\n\n",
            "note: |+\n  two\n  lines\n\n\n",
        ] {
            let content = format!("{}{block}{}", &task[..close], &task[close..]);
            assert_eq!(rendered_back(&content), content, "{block:?}");
        }
    }
}
