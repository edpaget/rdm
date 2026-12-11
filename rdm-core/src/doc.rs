//! The generic plan document: a frontmatter of top-level entries, each kept
//! as its source text, and a markdown body.
//!
//! Every plan document rdm stores — project, roadmap, phase, task, plan,
//! review, run, archived or not — is read into a [`Doc`] and written from
//! one. A [`Doc`] does not know which kind it holds and parses no value;
//! typing happens only in a view, [`Document<T>`](crate::document::Document),
//! which is read from a [`Doc`] and rendered back into one.

use crate::error::{Error, FrontmatterError, Result};
use crate::frontmatter::{self, Entry};
use crate::markdown::{self, lines_before};

/// A plan document seen generically: its top-level frontmatter entries in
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
    pub(crate) fn from_parts(entries: Vec<Entry>, body: String) -> Doc {
        Doc { entries, body }
    }

    /// The document's entries and body, taken apart.
    pub(crate) fn into_parts(self) -> (Vec<Entry>, String) {
        (self.entries, self.body)
    }

    /// The document's top-level entries, in file order.
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Reads a markdown document with YAML frontmatter into its entries and
    /// body.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::doc::Doc;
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

/// A store holding a document of every kind rdm writes, for tests that walk
/// every stored document.
#[cfg(test)]
pub(crate) mod every_kind_support {
    use chrono::{TimeZone, Utc};

    use crate::model::{ReviewTarget, RunDriver, RunTarget, Verdict};
    use crate::ops::{
        CreatePhase, CreatePlan, CreateReview, CreateRoadmap, CreateRun, CreateTask, ReasonUpdate,
    };
    use crate::store::MemoryStore;

    /// The minted ids of the documents [`store_with_every_kind`] writes.
    pub(crate) struct Ids {
        /// The review's id.
        pub(crate) review: String,
        /// The run's id.
        pub(crate) run: String,
    }

    /// A store holding project `p`; roadmap `live` with phase
    /// `phase-1-first`; roadmap `old`, with the same phase, archived; task
    /// `fix-it`; plan `fix-it-plan`; a submitted review with a comment; and
    /// a run with an ended unit.
    pub(crate) fn store_with_every_kind() -> (MemoryStore, Ids) {
        use crate::ops::{phase, plan, project, reviews, roadmap, runs, task};

        let mut store = MemoryStore::new();
        project::create_project(&mut store, "p", "P").unwrap();
        for slug in ["live", "old"] {
            roadmap::create_roadmap(
                &mut store,
                CreateRoadmap {
                    project: "p",
                    slug,
                    title: "A roadmap",
                    body: Some("Summary.\n"),
                    tags: Some(vec!["x".to_string()]),
                    ..Default::default()
                },
            )
            .unwrap();
            phase::create_phase(
                &mut store,
                CreatePhase {
                    project: "p",
                    roadmap: slug,
                    slug: "first",
                    title: "First",
                    number: Some(1),
                    body: Some("## Context\n\nDetails.\n"),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        phase::set_phase_blocked_reason(
            &mut store,
            "p",
            "live",
            "phase-1-first",
            ReasonUpdate::Set("waiting on\nanother team\n".to_string()),
        )
        .unwrap();
        task::create_task(
            &mut store,
            CreateTask {
                project: "p",
                slug: "fix-it",
                title: "Fix it: now",
                body: Some("Details.\n"),
                ..Default::default()
            },
        )
        .unwrap();
        task::set_task_close_reason(
            &mut store,
            "p",
            "fix-it",
            ReasonUpdate::Set("done\nhere".to_string()),
        )
        .unwrap();
        plan::create_plan(
            &mut store,
            CreatePlan {
                project: "p",
                slug: "fix-it-plan",
                title: "Plan",
                implements: ReviewTarget::from(crate::item_ref::ItemRef::Task {
                    slug: "fix-it".to_string(),
                }),
                supersedes: None,
                body: Some("## Approach\n\nSteps.\n"),
            },
        )
        .unwrap();
        let review = reviews::create_review(
            &mut store,
            CreateReview {
                project: "p",
                author: "ed",
                target: ReviewTarget::Item(crate::item_ref::ItemRef::Task {
                    slug: "fix-it".to_string(),
                }),
                body: Some("Summary.\n"),
                implements: None,
                change_branch: None,
                follows: None,
            },
        )
        .unwrap();
        let review_id = review.frontmatter.id;
        reviews::add_comment(
            &mut store,
            crate::ops::reviews::AddComment {
                project: "p",
                review_id: &review_id,
                body: "Line one.\nLine two.\n",
                ..Default::default()
            },
        )
        .unwrap();
        reviews::submit_review(&mut store, "p", &review_id, Some(Verdict::Comment)).unwrap();
        let now = Utc.with_ymd_and_hms(2026, 9, 24, 15, 30, 12).unwrap();
        let run = runs::create_run(
            &mut store,
            CreateRun {
                project: "p",
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap("live".to_string()),
                session_uuid: None,
                args: Some("live"),
                now,
            },
        )
        .unwrap();
        let run_id = run.frontmatter.id;
        runs::start_unit(&mut store, "p", &run_id, "phase-1-first", now).unwrap();
        runs::end_unit(&mut store, "p", &run_id, "reviewed\nwith notes", now).unwrap();
        roadmap::archive_roadmap(&mut store, "p", "old", true).unwrap();

        (
            store,
            Ids {
                review: review_id,
                run: run_id,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::every_kind_support::store_with_every_kind;
    use super::*;
    use crate::document::unknown_keys_support::{BLOCK, CANONICAL, with_unknown_keys};
    use crate::store::{DirEntryKind, MemoryStore, RelPath, Store};

    /// `content` read into a [`Doc`] and rendered back.
    fn round_trip(content: &str) -> String {
        Doc::parse(content)
            .unwrap_or_else(|err| panic!("{err}\n{content}"))
            .render()
            .unwrap_or_else(|err| panic!("{err}\n{content}"))
    }

    /// Every file under `dir` in `store`, recursively.
    fn files_under(store: &MemoryStore, dir: &RelPath, files: &mut Vec<RelPath>) {
        for entry in store.list(dir).unwrap() {
            let path = RelPath::new(&format!("{}/{}", dir.as_str(), entry.name)).unwrap();
            match entry.kind {
                DirEntryKind::Dir => files_under(store, &path, files),
                DirEntryKind::File => files.push(path),
            }
        }
    }

    /// The kind of plan document stored at `path`, as the kind registry
    /// classifies it: a project's `project.md` is the scope, not a kind.
    fn kind_of(path: &str) -> String {
        if path == crate::paths::project_md_path("p").as_str() {
            return "project".to_string();
        }
        let Some(at) = crate::builtin_kinds::builtin().classify(path) else {
            return "other".to_string();
        };
        if at.layout() == crate::builtin_kinds::ARCHIVE {
            format!("archived {}", at.kind())
        } else {
            at.kind().to_string()
        }
    }

    #[test]
    fn every_document_rdm_writes_renders_back_byte_for_byte() {
        let (store, _) = store_with_every_kind();

        let mut files = Vec::new();
        files_under(&store, &RelPath::new("projects").unwrap(), &mut files);
        let mut kinds = BTreeSet::new();
        for path in files.iter().filter(|path| path.as_str().ends_with(".md")) {
            let content = store.read(path).unwrap();
            assert_eq!(round_trip(&content), content, "{}", path.as_str());
            kinds.insert(kind_of(path.as_str()));
        }
        let expected: BTreeSet<String> = [
            "project",
            "roadmap",
            "phase",
            "task",
            "plan",
            "review",
            "run",
            "archived roadmap",
            "archived phase",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(kinds, expected);
    }

    #[test]
    fn the_canonical_document_of_every_kind_renders_back_byte_for_byte() {
        for (kind, content) in CANONICAL {
            assert_eq!(&round_trip(content), content, "{kind}");
            let with_block = with_unknown_keys(content);
            assert!(with_block.contains(BLOCK), "{kind}");
            assert_eq!(
                round_trip(&with_block),
                with_block,
                "{kind} with unknown keys"
            );
        }
    }

    #[test]
    fn every_unknown_spelling_renders_back_byte_for_byte() {
        let task = CANONICAL
            .iter()
            .find(|(kind, _)| *kind == "task")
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
            assert_eq!(round_trip(&content), content, "{block:?}");
        }
    }

    #[test]
    fn a_repeated_key_is_two_entries() {
        let doc = Doc::parse("---\ndup: 1\nother: x\ndup: 2\n---\n").unwrap();
        assert_eq!(doc.keys().filter(|key| *key == "dup").count(), 2);
        assert_eq!(doc.entry("dup"), Some("dup: 1"));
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
