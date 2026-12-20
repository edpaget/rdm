//! Document I/O primitives for plan repo data.
//!
//! These functions read and write plan repo documents (configs, roadmaps,
//! phases, tasks) through a [`Store`].  They have no dependency on
//! a [`Store`] and can be used standalone.

use crate::config::Config;
use crate::document::Document;
use crate::error::{Error, Result};
use crate::model::Project;
use rdm_kernel::store::{RelPath, Store};

/// Parses the text of the document stored at `path`, so a frontmatter
/// failure names the document it came from.
///
/// For a kind whose loader lives outside `rdm-core` and reads the file
/// through its own path builder.
///
/// # Errors
///
/// Returns [`Error::FrontmatterParse`] naming `path` when the frontmatter is
/// malformed or does not fit `T`, or any other parse error
/// [`Document::parse`] reports.
pub fn parse_stored<T>(path: &RelPath, content: &str) -> Result<Document<T>>
where
    T: for<'de> serde::Deserialize<'de> + crate::document::DeclaredKeys,
{
    Document::parse(content).map_err(|err| match err {
        Error::FrontmatterParse(problem) => {
            Error::FrontmatterParse(problem.in_document(path.as_str()))
        }
        other => other,
    })
}

/// Parses the text the document stored at `path` had at revision `sha`, so a
/// frontmatter failure names that revision and not only a file that may be
/// fine as it stands now.
///
/// # Errors
///
/// Returns [`Error::FrontmatterParse`] naming `path` and the revision `sha`,
/// as given, when the frontmatter in `content` is malformed or does not fit
/// `T`. Any other parse error [`Document::parse`] reports is returned as it
/// is, without the revision.
pub fn parse_stored_at<T>(path: &RelPath, sha: &str, content: &str) -> Result<Document<T>>
where
    T: for<'de> serde::Deserialize<'de> + crate::document::DeclaredKeys,
{
    parse_stored(path, content).map_err(|err| match err {
        Error::FrontmatterParse(problem) => Error::FrontmatterParse(problem.at_revision(sha)),
        other => other,
    })
}

/// Loads and parses `rdm.toml` from the plan repo root.
///
/// # Errors
///
/// Returns [`Error::ConfigNotFound`] if `rdm.toml` does not exist,
/// [`Error::Io`] on read failure, or [`Error::ConfigParse`] if the file
/// is not valid TOML.
pub fn load_config(store: &impl Store) -> Result<Config> {
    let path = crate::paths::config_path();
    if !store.exists(&path) {
        return Err(Error::ConfigNotFound);
    }
    let content = store.read(&path)?;
    Config::from_toml(&content)
}

/// Writes `rdm.toml` **through the store**, so the write is journaled like
/// any other.
///
/// This exists because `rdm.toml` used to be written by a raw `fs::write`
/// that bypassed the `Store` entirely. Under session-scoped committing a
/// store-bypassing write belongs to no changeset, so `rdm init --remote`'s
/// config commit would have become a silent no-op. Routing the write is the
/// fix; an exemption list is not.
///
/// Flushes immediately via [`Store::commit`], so the caller's very next
/// scoped commit carries the file.
///
/// # Errors
///
/// Returns [`Error::ConfigParse`] if the config cannot be serialized, or
/// [`Error::Io`] if the write or flush fails.
pub fn save_config(store: &mut impl Store, config: &Config) -> Result<()> {
    let toml_str = config.to_toml()?;
    store.write(&crate::paths::config_path(), toml_str)?;
    Ok(store.commit()?)
}

/// Loads and parses a project document from the store.
///
/// # Errors
///
/// Returns [`Error::ProjectNotFound`] if the project directory or
/// `project.md` does not exist, [`Error::Io`] on read failure, or
/// [`Error::FrontmatterMissing`]/[`Error::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_project(store: &impl Store, name: &str) -> Result<Document<Project>> {
    let path = crate::paths::project_md_path(name);
    if !store.exists(&path) {
        return Err(Error::ProjectNotFound(name.to_string()));
    }
    let content = store.read(&path)?;
    parse_stored(&path, &content)
}

/// Raises `rdm.toml`'s `min_rdm_version` to the first release that reads
/// link-spelled references, staging the edit through `store` only when the
/// declared value is lower. A store without `rdm.toml` is left alone.
///
/// # Errors
///
/// Returns [`Error::LinksFloorConfigParse`] if `rdm.toml` is not valid
/// TOML, [`Error::InvalidConfigValue`] if its `min_rdm_version` is
/// malformed, or [`Error::Io`] if reading or writing it fails.
///
/// Public because core no longer writes roadmaps: the roadmaps extension's
/// `write_roadmap` (`rdm_ext_roadmaps::io`) and its `promote_task`
/// (`rdm_ext_roadmaps::promote`), which write link-spelled roadmaps, call it
/// to raise the floor before they write.
pub fn ensure_links_min_rdm_version(store: &mut impl Store) -> Result<()> {
    if let Some(raised) = links_floor_raise(store)? {
        store.write(&crate::paths::config_path(), raised)?;
    }
    Ok(())
}

/// The text `rdm.toml` takes once its `min_rdm_version` is raised to the
/// first release that reads link-spelled references, or `None` when the
/// store has no `rdm.toml` or its value is that high already. Nothing is
/// written.
///
/// # Errors
///
/// Returns [`Error::LinksFloorConfigParse`] if `rdm.toml` is not valid
/// TOML, [`Error::InvalidConfigValue`] if its `min_rdm_version` is
/// malformed, or [`Error::Io`] if reading it fails.
///
/// Public because the link migration (`rdm_ext_links::migrate`) stages the
/// raised text in the same changeset as the documents it respells, and the
/// roadmaps writer raises it through [`ensure_links_min_rdm_version`]: both
/// raise the one floor.
pub fn links_floor_raise(store: &impl Store) -> Result<Option<String>> {
    let path = crate::paths::config_path();
    if !store.exists(&path) {
        return Ok(None);
    }
    let current = store.read(&path)?;
    let floor = crate::config::links_min_rdm_version();
    crate::config::raise_min_rdm_version(&current, &floor).map_err(|err| match err {
        Error::ConfigParse(source) => Error::LinksFloorConfigParse {
            path: path.as_str().to_string(),
            source,
        },
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixture::Step;
    use rdm_kernel::store::MemoryStore;

    fn setup_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        // Write a minimal config
        store
            .write(
                &crate::paths::config_path(),
                "default_project = \"test\"\n".to_string(),
            )
            .unwrap();
        // Write a project file
        let project_doc = Document {
            frontmatter: Project {
                name: "test".to_string(),
                title: "Test Project".to_string(),
                source: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        store
            .write(
                &crate::paths::project_md_path("test"),
                project_doc.render().unwrap(),
            )
            .unwrap();
        store
    }

    #[test]
    fn load_config_returns_parsed_config() {
        let store = setup_store();
        let config = load_config(&store).unwrap();
        assert_eq!(config.default_project.as_deref(), Some("test"));
    }

    #[test]
    fn load_config_not_found() {
        let store = MemoryStore::new();
        assert!(matches!(load_config(&store), Err(Error::ConfigNotFound)));
    }

    #[test]
    fn load_project_returns_parsed_project() {
        let store = setup_store();
        let doc = load_project(&store, "test").unwrap();
        assert_eq!(doc.frontmatter.title, "Test Project");
    }

    #[test]
    fn load_project_not_found() {
        let store = setup_store();
        assert!(matches!(
            load_project(&store, "nonexistent"),
            Err(Error::ProjectNotFound(_))
        ));
    }

    // -- the roadmap and phase kinds' readers --

    // -- load_*_at history-aware loaders --

    // -- malformed frontmatter names the document and the problem --

    const STEP_FILE: &str = "projects/test/shelves/alpha/one.md";

    /// A step whose `status` is not a step status: a type error on line 4
    /// of the file.
    const MISTYPED_STEP: &str = "---\nphase: 1\ntitle: One\nstatus: nearly\n---\n\nBody.\n";

    /// A step whose title opens a quote that never closes: a syntax error
    /// the reader places at the opening quote, on line 3 of the file.
    const UNTERMINATED_STEP: &str = "---\nphase: 1\ntitle: \"One\nstatus: done\n---\n\nBody.\n";

    /// `content`, stored at [`STEP_FILE`], read as a step.
    fn parse_step(content: &str) -> Result<Document<Step>> {
        parse_stored(&RelPath::new(STEP_FILE).unwrap(), content)
    }

    fn frontmatter_error(err: Error) -> rdm_kernel::FrontmatterError {
        match err {
            Error::FrontmatterParse(problem) => problem,
            other => panic!("expected Error::FrontmatterParse, got {other:?}"),
        }
    }

    #[test]
    fn a_mistyped_step_names_its_document_the_problem_and_the_line() {
        let err = parse_step(MISTYPED_STEP).unwrap_err();
        let message = err.to_string();
        let problem = frontmatter_error(err);

        assert_eq!(problem.document(), Some(STEP_FILE));
        assert_eq!(problem.revision(), None);
        assert!(
            problem.problem().contains("unknown variant `nearly`"),
            "{problem:?}"
        );
        assert_eq!(problem.line(), Some(4));
        assert_eq!(problem.column(), Some(9));
        assert!(
            message.starts_with(&format!("failed to parse frontmatter in {STEP_FILE}: ")),
            "{message}"
        );
        assert!(message.contains(problem.problem()), "{message}");
        assert!(message.ends_with(" at line 4, column 9"), "{message}");
    }

    #[test]
    fn a_step_with_broken_yaml_names_its_document_the_problem_and_the_line() {
        let err = parse_step(UNTERMINATED_STEP).unwrap_err();
        let message = err.to_string();
        let problem = frontmatter_error(err);

        assert_eq!(problem.document(), Some(STEP_FILE));
        assert!(!problem.problem().is_empty());
        assert_eq!(problem.line(), Some(3));
        assert!(problem.column().is_some());
        assert!(message.contains(STEP_FILE), "{message}");
        assert!(message.contains(problem.problem()), "{message}");
        assert!(message.contains(" at line 3, column "), "{message}");
    }

    #[test]
    fn a_bare_string_parse_names_no_document() {
        for (content, line) in [(MISTYPED_STEP, 4), (UNTERMINATED_STEP, 3)] {
            let err = Document::<Step>::parse(content).unwrap_err();
            let message = err.to_string();
            let problem = frontmatter_error(err);

            assert_eq!(problem.document(), None);
            assert_eq!(problem.line(), Some(line));
            assert!(
                message.starts_with("failed to parse frontmatter: "),
                "{message}"
            );
        }
    }

    #[test]
    fn a_malformed_historical_revision_names_its_document() {
        let broken = "a".repeat(40);
        let err =
            parse_stored_at::<Step>(&RelPath::new(STEP_FILE).unwrap(), &broken, MISTYPED_STEP)
                .unwrap_err();
        let message = err.to_string();
        let problem = frontmatter_error(err);

        assert_eq!(problem.document(), Some(STEP_FILE));
        // The file as it stands may be fine: the revision says where to look.
        assert_eq!(problem.revision(), Some(broken.as_str()));
        assert!(
            problem.problem().contains("unknown variant `nearly`"),
            "{problem:?}"
        );
        assert_eq!(problem.line(), Some(4));
        assert!(
            message.starts_with(&format!(
                "failed to parse frontmatter in {STEP_FILE} at {broken}: "
            )),
            "{message}"
        );
    }

    #[test]
    fn a_frontmatter_line_counts_from_the_top_of_the_file() {
        // Blank lines ahead of the opening delimiter push every line down.
        let content = format!("\n\n{MISTYPED_STEP}");
        let problem = frontmatter_error(Document::<Step>::parse(&content).unwrap_err());
        assert_eq!(problem.line(), Some(6));
    }

    #[test]
    fn a_frontmatter_position_is_a_place_in_the_file_as_it_is_written() {
        // The reader is handed a rewritten text in both: a raw U+2028 read
        // as a line break, and a bare word quoted. Neither moves the place.
        let cases = [
            (
                "---\nphase: 1\ntitle: 'a\u{2028}  b'\nstatus: nearly\n---\n",
                " at line 4, column 9",
            ),
            (
                "---\n{phase: 1, title: 0X1F, status: nearly}\n---\n",
                " at line 2, column 33",
            ),
        ];
        for (content, position) in cases {
            let message = parse_step(content).unwrap_err().to_string();
            assert!(message.contains("unknown variant `nearly`"), "{message}");
            assert!(message.ends_with(position), "{message}");
        }
    }

    // -- files the previous writer wrote --
    //
    // Each constant is a whole file as `serde_yaml` wrote it: the text was
    // generated once, while that writer was the one in use, and is kept as
    // written. It is never generated again; the writer in use now lays the
    // same documents out differently. `\u{2028}` stands for the raw
    // character, which that writer put in the file unescaped.

    const PREVIOUS_PROJECT: &str = "\
---
name: rdm
title: 'Roadmaps: the tool'
source:
  repo: https://example.com/rdm.git
  default_branch: main
---

The project.
";

    /// What [`PREVIOUS_PROJECT`] holds.
    fn previous_project() -> Document<Project> {
        Document {
            frontmatter: Project {
                name: "rdm".to_string(),
                title: "Roadmaps: the tool".to_string(),
                source: Some(crate::model::Source {
                    repo: "https://example.com/rdm.git".to_string(),
                    default_branch: Some("main".to_string()),
                }),
            },
            body: "The project.\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    /// Stores `file`, a file the previous writer wrote, at `path` and
    /// asserts that it is read to `expected`, that writing what was read
    /// and reading it again gives the same document, and that writing that
    /// a second time leaves the stored bytes as the first write left them.
    /// Each file holds single quotes, so it is not written back as it was:
    /// the first write reformats it, and only the first.
    fn assert_previous_file_keeps_its_document<T>(
        path: &RelPath,
        file: &str,
        expected: &Document<T>,
        load: impl Fn(&MemoryStore) -> Result<Document<T>>,
        write: impl Fn(&mut MemoryStore, &Document<T>) -> Result<()>,
    ) where
        T: PartialEq + std::fmt::Debug,
    {
        let mut store = MemoryStore::new();
        store.write(path, file.to_string()).unwrap();

        let loaded = load(&store).unwrap();
        assert_eq!(&loaded, expected, "{path}: as the previous writer left it");

        write(&mut store, &loaded).unwrap();
        let first = store.read(path).unwrap();
        let reloaded = load(&store).unwrap();
        assert_eq!(&reloaded, expected, "{path}: once rewritten\n{first}");
        assert_ne!(first, file, "{path}: rewritten as it was");

        write(&mut store, &reloaded).unwrap();
        let second = store.read(path).unwrap();
        assert_eq!(second, first, "{path}: written a second time");
    }

    #[test]
    fn a_file_the_previous_writer_wrote_keeps_its_document_through_a_rewrite() {
        // A project has no `write_project`: its row renders the document
        // and stores the text itself.
        let project = crate::paths::project_md_path("rdm");
        assert_previous_file_keeps_its_document(
            &project,
            PREVIOUS_PROJECT,
            &previous_project(),
            |store| Document::parse(&store.read(&project)?),
            |store, doc| Ok(store.write(&project, doc.render()?)?),
        );
    }
}
