//! The kind core still declares, registered on the generic
//! [kind registry](crate::kind).
//!
//! The review kind is declared here as a [`KindSpec`](crate::kind::KindSpec):
//! where its files live (an `active` layout), its ID, its presentation roles,
//! its reference fields and its comment parts.
//! [`builtin`](crate::builtin_kinds::builtin) is the registry
//! holding it, over [`base_registry`](crate::vocabulary::base_registry); the
//! `task`, `plan`, `roadmap` and `phase` kinds are the tasks, plans and
//! roadmaps extensions'. An extension declares the other kinds rdm stores:
//! the extension host registers them beside this one, so a full rdm reads
//! its host's registry, not this one.
//!
//! A project is not a kind: it is the scope every layout binds as
//! `{project}`, and `project.md` and `rdm.toml` stay where
//! [`paths`](crate::paths) puts them.

use std::sync::LazyLock;

use crate::document::DeclaredKeys;
use crate::error::{Error, Result};
use crate::kernel::error::ViewError;
use crate::kind::{
    Backlink, DocRef, FieldCommit, KindHooks, KindRegistry, KindSpec, Layout, Parts,
    ReferenceField, Roles,
};
use crate::model::Review;
use crate::store::RelPath;

pub use crate::vocabulary::{
    ACTIVE, ARCHIVE, CHANGE, IMPLEMENTS, PHASE, PLAN, RESERVED_ROADMAP_SLUGS, REVIEW, ROADMAP,
    TASK, is_reserved_roadmap_slug, legacy_phase_remainder, phase_stem_alias_form,
};

/// Parses `text`, stored at `path`, as a review and checks its stored
/// target identity: what loading a review checks.
fn review_check(path: &RelPath, text: &str) -> std::result::Result<(), ViewError> {
    review_identity(path, text).map_err(ViewError::new)
}

/// What [`review_check`] checks, raising the error loading the review would.
fn review_identity(path: &RelPath, text: &str) -> Result<()> {
    crate::io::parse_stored::<Review>(path, text)?
        .frontmatter
        .target
        .validate_stored_identity()
}

static REVIEW_KIND: KindSpec = KindSpec {
    name: REVIEW,
    id: "{review}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/reviews/{review}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: None,
        status: Some("state"),
        searchable: true,
        ref_keys: &["id"],
        commit: None,
        statuses: &[],
    },
    references: &[ReferenceField {
        field: IMPLEMENTS,
        rel: IMPLEMENTS,
        relative: "{value}",
        backlinks: Backlink::Onward,
        link_floor: false,
    }],
    view_check: Some(review_check),
    hooks: KindHooks {
        missing: Some(review_missing),
        commit_refs: Some(review_field_commits),
        describe: Some(<crate::model::Review as crate::describe::Describe>::describe),
        declared_keys: Some(<Review as DeclaredKeys>::declared_keys),
    },
    parts: Some(Parts {
        field: "comments",
        name: "comment",
        number: "id",
        body: "body",
        fragment: Some("c"),
    }),
};

/// The review kind's [`KindHooks::commit_refs`]:
/// [`Review::commit_refs`](crate::model::Review::commit_refs) of the review
/// stored at `path` as `text`, each a [`FieldCommit`] on the comment
/// carrying it, or on the review itself.
///
/// # Errors
///
/// What loading the review would raise when its text does not parse.
fn review_field_commits(
    path: &RelPath,
    text: &str,
) -> std::result::Result<Vec<FieldCommit>, ViewError> {
    let review = crate::io::parse_stored::<Review>(path, text)
        .map_err(ViewError::new)?
        .frontmatter;
    Ok(review
        .commit_refs()
        .into_iter()
        .map(|found| FieldCommit {
            field: found.field,
            part: found.comment,
            rev: found.rev,
        })
        .collect())
}

/// A missing review: what [`crate::io::load_review`] raises.
fn review_missing(doc: &DocRef) -> ViewError {
    ViewError::new(Error::ReviewNotFound(doc.id().to_string()))
}

static BUILTIN: LazyLock<KindRegistry> = LazyLock::new(|| {
    let mut registry = crate::vocabulary::base_registry().clone();
    registry
        .register(REVIEW_KIND)
        .expect("the review kind spec is well formed");
    registry
});

/// The registry of the kind core declares, built once per process, with
/// [`CHANGE`] reserved.
///
/// To register another kind alongside it, register it on a clone.
///
/// # Panics
///
/// Only if a builtin kind spec is malformed, which a unit test rules out.
///
/// # Examples
///
/// ```
/// use rdm_core::builtin_kinds::{ACTIVE, REVIEW, builtin};
///
/// let path = builtin()
///     .path(REVIEW, ACTIVE, &[("project", "p"), ("review", "2026-07-01-1430-a1b2")])
///     .unwrap();
/// assert_eq!(path.as_str(), "projects/p/reviews/2026-07-01-1430-a1b2.md");
/// assert_eq!(builtin().classify(path.as_str()).unwrap().label(), "review/2026-07-01-1430-a1b2");
/// ```
#[must_use]
pub fn builtin() -> &'static KindRegistry {
    &BUILTIN
}

/// A store holding a document of every kind core declares, for tests that
/// walk every stored document.
#[cfg(test)]
pub(crate) mod every_kind_support {
    use chrono::{TimeZone, Utc};

    use crate::document::Document;
    use crate::model::{ReviewTarget, Verdict};
    use crate::store::MemoryStore;

    /// The minted ids of the documents [`store_with_every_kind`] writes.
    pub(crate) struct Ids {
        /// The review's id.
        pub(crate) review: String,
    }

    /// A store holding project `p` and a submitted review with a comment on
    /// task `fix-it`, which is not stored (the tasks, plans and roadmaps
    /// extensions declare the task, plan, roadmap and phase kinds).
    pub(crate) fn store_with_every_kind() -> (MemoryStore, Ids) {
        use crate::ops::project;

        let mut store = MemoryStore::new();
        project::create_project(&mut store, "p", "P").unwrap();
        // A review is written as its kind's typed view: the review
        // operations live in the reviews extension, outside this crate.
        let review_id = "2026-09-24-1529-c3d4".to_string();
        let written_at = Utc.with_ymd_and_hms(2026, 9, 24, 15, 29, 0).unwrap();
        let review = Document {
            frontmatter: crate::model::Review {
                id: review_id.clone(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(crate::item_ref::ItemRef::Task {
                    slug: "fix-it".to_string(),
                }),
                state: crate::model::ReviewState::Submitted,
                verdict: Some(Verdict::Comment),
                created: written_at,
                submitted: Some(written_at),
                created_commit: None,
                implements: None,
                change_branch: None,
                follows: None,
                comments: vec![crate::model::ReviewComment {
                    id: 1,
                    doc: None,
                    status: crate::model::ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: None,
                    anchor_state: Some(crate::model::AnchorState::WholeDocument),
                    intended_path: None,
                    document: None,
                    body: "Line one.\nLine two.\n".to_string(),
                    reply: None,
                }],
            },
            body: "Summary.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        crate::io::write_review(&mut store, "p", &review_id, &review).unwrap();
        (store, Ids { review: review_id })
    }
}

/// Every document rdm writes, of every kind, renders back from a
/// [`Doc`](crate::doc::Doc) byte for byte.
#[cfg(test)]
mod doc_round_trip {
    use std::collections::BTreeSet;

    use super::every_kind_support::store_with_every_kind;
    use crate::doc::Doc;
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
        let expected: BTreeSet<String> = ["project", "review"]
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
            assert_eq!(round_trip(&content), content, "{block:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::every_kind_support::store_with_every_kind;
    use super::*;
    use crate::store::{DirEntryKind, MemoryStore, Store};

    /// Every file under `dir` in `store`, recursively.
    fn files_under(store: &MemoryStore, dir: &RelPath, files: &mut Vec<String>) {
        for entry in store.list(dir).unwrap() {
            let path = dir.join(&entry.name).unwrap();
            match entry.kind {
                DirEntryKind::Dir => files_under(store, &path, files),
                DirEntryKind::File => files.push(path.as_str().to_string()),
            }
        }
    }

    #[test]
    fn every_builtin_name_constant_is_registered() {
        let names: Vec<&str> = builtin().kinds().map(|kind| kind.name()).collect();
        assert_eq!(names, [REVIEW]);
        for kind in builtin().kinds() {
            let layouts: Vec<&str> = kind.layouts().iter().map(|l| l.name).collect();
            assert_eq!(layouts, [ACTIVE], "{}", kind.name());
        }
    }

    #[test]
    fn every_builtin_kind_registers_with_its_parts() {
        for kind in builtin().kinds() {
            let expected = (kind.name() == REVIEW).then_some(Parts {
                field: "comments",
                name: "comment",
                number: "id",
                body: "body",
                fragment: Some("c"),
            });
            assert_eq!(kind.parts().copied(), expected, "{}", kind.name());
        }
        let implements = builtin()
            .kind(REVIEW)
            .unwrap()
            .reference(IMPLEMENTS)
            .unwrap();
        assert_eq!(implements.rel, IMPLEMENTS);
    }

    #[test]
    fn builtin_paths_round_trip_through_classify() {
        let values = [
            ("project", "p"),
            ("roadmap", "r"),
            ("stem", "phase-1-a"),
            ("task", "t"),
            ("plan", "pl"),
            ("review", "2026-07-01-1430-a1b2"),
        ];
        for kind in builtin().kinds() {
            for layout in kind.layouts() {
                let path = builtin()
                    .path(kind.name(), layout.name, &values)
                    .unwrap_or_else(|| panic!("{} {}", kind.name(), layout.name));
                let at = builtin().classify(path.as_str()).unwrap();
                assert_eq!(at.kind(), kind.name(), "{path}");
                assert_eq!(at.layout(), layout.name, "{path}");
                for (var, value) in at.bindings() {
                    assert_eq!(Some(value.as_str()), values_of(&values, var), "{path}");
                }
            }
        }
    }

    fn values_of<'a>(values: &[(&str, &'a str)], var: &str) -> Option<&'a str> {
        values.iter().find(|(k, _)| *k == var).map(|(_, v)| *v)
    }

    #[test]
    fn every_document_rdm_writes_is_enumerated_through_a_registered_kind() {
        let (store, ids_written) = store_with_every_kind();
        let p = [("project", "p")];
        let labels = |kind: &str, layout: &str, bound: &[(&str, &str)]| -> Vec<String> {
            builtin()
                .enumerate(&store, kind, Some(layout), bound)
                .unwrap()
                .into_iter()
                .map(|found| found.at.label())
                .collect()
        };
        assert_eq!(
            labels(REVIEW, ACTIVE, &p),
            [format!("review/{}", ids_written.review)]
        );

        // Together the kinds account for every document but `project.md`.
        let mut enumerated = BTreeSet::new();
        for kind in builtin().kinds() {
            for found in builtin().enumerate(&store, kind.name(), None, &[]).unwrap() {
                assert!(enumerated.insert(found.path.as_str().to_string()));
            }
        }
        let mut written = Vec::new();
        files_under(&store, &RelPath::new("projects").unwrap(), &mut written);
        let written: BTreeSet<String> = written
            .into_iter()
            .filter(|path| path.ends_with(".md") && path != "projects/p/project.md")
            .collect();
        assert_eq!(enumerated, written);

        // The typed list returns the same documents.
        assert_eq!(
            ids(crate::io::list_reviews(&store, "p").unwrap()),
            [ids_written.review]
        );
    }

    /// The ids of a typed list.
    fn ids<T>(list: Vec<(String, T)>) -> Vec<String> {
        list.into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn every_builtin_document_classifies_to_a_doc_ref_its_kind_accepts() {
        let (store, _) = store_with_every_kind();
        let mut seen = 0;
        for kind in builtin().kinds() {
            for found in builtin().enumerate(&store, kind.name(), None, &[]).unwrap() {
                let at = &found.at;
                let doc = at.doc_ref();
                assert_eq!(builtin().doc_ref(at.kind(), at.id()), Some(doc.clone()));
                if at.layout() == kind.layouts()[0].name {
                    let project = at.var("project").unwrap();
                    assert_eq!(builtin().doc_path(&doc, project), Some(found.path.clone()));
                }
                seen += 1;
            }
        }
        assert!(seen >= 1, "{seen}");
    }

    #[test]
    fn change_is_reserved_and_never_a_kind() {
        assert!(builtin().kind(CHANGE).is_none());
        assert_eq!(
            builtin().reserved(CHANGE),
            Some(crate::vocabulary::CHANGE_NOTE)
        );
    }

    #[test]
    fn the_review_reference_field_expands_bare_entries() {
        let implements = builtin().kind(REVIEW).unwrap().reference("implements");
        assert_eq!(
            implements.unwrap().relative_ref(&[], "task/fix").as_deref(),
            Some("task/fix")
        );
        assert!(
            builtin()
                .kind(REVIEW)
                .unwrap()
                .reference("target")
                .is_none()
        );
    }

    // --- Tags on every builtin kind ---

    use crate::doc::Doc;
    use crate::document::Document;
    use crate::tags;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    /// `text`, a stored document of `kind`, read through the kind's typed
    /// view and rendered back.
    fn typed_round_trip(kind: &str, text: &str) -> String {
        fn through<T>(text: &str) -> String
        where
            T: for<'de> serde::Deserialize<'de> + DeclaredKeys + serde::Serialize,
        {
            Document::<T>::parse(text)
                .unwrap_or_else(|err| panic!("{err}\n{text}"))
                .render()
                .unwrap()
        }
        match kind {
            REVIEW => through::<Review>(text),
            other => panic!("not a builtin kind: {other}"),
        }
    }

    /// Writes tags `k, x` on every stored document of every builtin kind, in
    /// every layout, returning how many documents of each kind it wrote.
    fn tag_every_document(store: &mut MemoryStore) -> Vec<(&'static str, usize)> {
        let mut written = Vec::new();
        for kind in builtin().kinds() {
            let found = builtin().enumerate(store, kind.name(), None, &[]).unwrap();
            for doc in &found {
                let mut parsed = Doc::parse(&store.read(&doc.path).unwrap()).unwrap();
                tags::write(&mut parsed, Some(strings(&["k", "x"]))).unwrap();
                store.write(&doc.path, parsed.render().unwrap()).unwrap();
            }
            written.push((kind.name(), found.len()));
        }
        written
    }

    #[test]
    fn every_builtin_kind_accepts_and_preserves_tags() {
        let (mut store, _) = store_with_every_kind();
        let written = tag_every_document(&mut store);
        assert!(written.iter().all(|(_, n)| *n > 0), "{written:?}");

        for kind in builtin().kinds() {
            for found in builtin().enumerate(&store, kind.name(), None, &[]).unwrap() {
                let text = store.read(&found.path).unwrap();
                let label = found.path.as_str();
                // (a) The kind's typed view accepts it.
                kind.view_check().unwrap()(&found.path, &text)
                    .unwrap_or_else(|err| panic!("{label}: {err}"));
                // (b) The kernel reads the tags back.
                assert_eq!(
                    tags::read(&Doc::parse(&text).unwrap()).unwrap(),
                    Some(strings(&["k", "x"])),
                    "{label}"
                );
                // (c) A typed rewrite keeps them, with the same value.
                let rewritten = typed_round_trip(kind.name(), &text);
                assert_eq!(
                    tags::read(&Doc::parse(&rewritten).unwrap()).unwrap(),
                    Some(strings(&["k", "x"])),
                    "{label}:\n{rewritten}"
                );
            }
        }
    }

    #[test]
    fn list_filters_every_builtin_kind_by_tags() {
        let (mut store, ids) = store_with_every_kind();
        let required = strings(&["k"]);
        assert!(
            tags::list(builtin(), &store, "p", &[], &required)
                .unwrap()
                .is_empty()
        );

        tag_every_document(&mut store);
        let listed: Vec<String> = tags::list(builtin(), &store, "p", &[], &required)
            .unwrap()
            .into_iter()
            .map(|tagged| tagged.doc.label())
            .collect();
        assert_eq!(listed, [format!("review/{}", ids.review)]);
        assert!(
            tags::list(builtin(), &store, "p", &[REVIEW], &strings(&["k", "nope"]))
                .unwrap()
                .is_empty()
        );
    }
}
