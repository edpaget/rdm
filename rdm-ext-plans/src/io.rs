//! The plan kind's readers and writer: a plan file read as, and written
//! from, its typed view ([`Plan`]).

use std::collections::BTreeMap;

use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::io::{parse_stored, parse_stored_at};
use rdm_core::item_ref::{ItemRef, canonical_item_ref};
use rdm_core::vocabulary::ACTIVE;
use rdm_core::vocabulary::PLAN;
use rdm_kernel::store::{Store, VersionedStore};

use crate::model::Plan;
use crate::{Error, Result};

/// Loads and parses an implementation-plan document from the store.
///
/// Parsing never validates the plan's `implements`/`supersedes` targets: a
/// plan whose implemented phase or task has been renamed or deleted (a
/// dangling reference) still loads, so renames never corrupt the plan store.
///
/// # Errors
///
/// Returns [`Error::PlanNotFound`] if the plan file does not exist,
/// [`CoreError::Io`] on read failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_plan(store: &impl Store, project: &str, plan_slug: &str) -> Result<Document<Plan>> {
    let path = crate::kind::plan_path(project, plan_slug);
    if !store.exists(&path) {
        return Err(Error::PlanNotFound(plan_slug.to_string()));
    }
    let content = store.read(&path)?;
    Ok(parse_stored(&path, &content)?)
}

/// Lists all implementation plans for a project, sorted by slug.
///
/// Returns `(slug, Document<Plan>)` tuples. Returns an empty vec when the
/// project has no `plans/` directory yet, mirroring
/// `rdm_ext_tasks::io::list_tasks` — a project that has never
/// had a plan is not an error. The plans extension lists and filters it
/// (`rdm_ext_plans::ops::filter_plans`); every other extension reads plans
/// through its `plan.*` operations.
///
/// # Errors
///
/// Returns [`CoreError::ProjectNotFound`] if the project doesn't exist,
/// [`CoreError::Io`] if the directory cannot be read, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if a plan file
/// has invalid frontmatter.
pub fn list_plans(store: &impl Store, project: &str) -> Result<Vec<(String, Document<Plan>)>> {
    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(CoreError::ProjectNotFound(project.to_string()).into());
    }
    let mut plans: Vec<(String, Document<Plan>)> = Vec::new();
    for found in
        crate::kind::registry().enumerate(store, PLAN, Some(ACTIVE), &[("project", project)])?
    {
        let slug = found.at.id().to_string();
        let doc = load_plan(store, project, &slug)?;
        plans.push((slug, doc));
    }
    plans.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(plans)
}

/// Every plan of a project by the item it implements, read once: what a
/// reader of many items' plans asks instead of listing the plans per item.
///
/// Both each plan's stored `implements` and the item asked for are folded by
/// [`rdm_core::item_ref::canonical_item_ref`], through the phase kind of the
/// registry, so `phase/auth/2` and `phase/auth/phase-2-ship` name the same
/// item here exactly as they do for `rdm backlinks`. `phase show` and
/// `task show` list this back-reference through the plans extension's
/// `plan.list`; this reader is for the repository's measurement tooling.
pub struct PlansByItem<'a, S> {
    kinds: &'a rdm_kernel::kind::KindRegistry,
    store: &'a S,
    project: &'a str,
    /// By the label of the folded item; the plans of each are slug-sorted.
    plans: BTreeMap<String, Vec<(String, Document<Plan>)>>,
}

impl<'a, S: Store> PlansByItem<'a, S> {
    /// Reads every plan of `project`. A project with no `plans/` directory
    /// yet has none.
    ///
    /// # Errors
    ///
    /// Same as [`list_plans`], plus any genuine store failure while folding a
    /// numeric phase stem.
    pub fn read(
        kinds: &'a rdm_kernel::kind::KindRegistry,
        store: &'a S,
        project: &'a str,
    ) -> Result<Self> {
        let mut by_item = Self {
            kinds,
            store,
            project,
            plans: BTreeMap::new(),
        };
        for (slug, doc) in list_plans(store, project)? {
            let key = by_item.key(&doc.frontmatter.implements)?;
            by_item.plans.entry(key).or_default().push((slug, doc));
        }
        Ok(by_item)
    }

    /// The plans implementing `target`, slug-sorted; empty when it has none.
    ///
    /// # Errors
    ///
    /// Any genuine store failure while folding a numeric phase stem.
    pub fn implementing(&self, target: &ItemRef) -> Result<&[(String, Document<Plan>)]> {
        Ok(self
            .plans
            .get(&self.key(target)?)
            .map_or(&[], Vec::as_slice))
    }

    fn key(&self, item: &ItemRef) -> Result<String> {
        Ok(canonical_item_ref(self.kinds, self.store, self.project, item)?.label())
    }
}

/// Loads a plan document with its body read at a specific git revision.
///
/// Metadata reflects the current state; only the body is replaced with the
/// version from `sha`.
///
/// # Errors
///
/// Returns [`Error::PlanNotFound`] if the plan does not currently exist,
/// [`CoreError::RevisionUnknown`] if `sha` is not a known revision,
/// [`CoreError::BodyAtRevisionMissing`] if `sha` exists but the plan file is
/// not present at that revision, [`CoreError::HistoryUnavailable`] if the
/// backend cannot serve history, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// historical content fails to parse.
pub fn load_plan_at(
    store: &impl VersionedStore,
    project: &str,
    plan_slug: &str,
    sha: &str,
) -> Result<Document<Plan>> {
    let mut doc = load_plan(store, project, plan_slug)?;
    let path = crate::kind::plan_path(project, plan_slug);
    let historical = store.fetch_body_at(&path, sha)?;
    doc.body = parse_stored_at::<Plan>(&path, sha, &historical)?.body;
    Ok(doc)
}

/// Writes an implementation-plan document to the store.
///
/// # Errors
///
/// Returns [`CoreError::Io`] if writing fails, or
/// [`CoreError::FrontmatterParse`] if the frontmatter cannot be serialized.
pub fn write_plan(
    store: &mut impl Store,
    project: &str,
    plan_slug: &str,
    doc: &Document<Plan>,
) -> Result<()> {
    let path = crate::kind::plan_path(project, plan_slug);
    let content = doc.render()?;
    store.write(&path, content)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PlanStatus;
    use rdm_ext_roadmaps::model::{Phase, PhaseStatus, Roadmap};
    use rdm_kernel::store::MemoryStore;

    /// A plan repo holding project `test`.
    fn setup_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "test", "Test").unwrap();
        store
    }

    #[test]
    fn load_plan_not_found() {
        let store = setup_store();
        assert!(matches!(
            load_plan(&store, "test", "nonexistent"),
            Err(Error::PlanNotFound(ref slug)) if slug == "nonexistent"
        ));
    }

    fn seed_plan(store: &mut MemoryStore, body: &str) {
        let doc = Document {
            frontmatter: Plan {
                project: "test".to_string(),
                plan: "design".to_string(),
                title: "Design".to_string(),
                implements: ItemRef::Task {
                    slug: "fix".to_string(),
                },
                supersedes: None,
                status: crate::model::PlanStatus::Draft,
                created: jiff::civil::date(2026, 5, 1),
                updated: jiff::civil::date(2026, 5, 1),
            },
            body: body.to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        write_plan(store, "test", "design", &doc).unwrap();
    }

    #[test]
    fn load_plan_at_returns_historical_body() {
        let mut store = setup_store();
        seed_plan(&mut store, "v1-plan");
        store.commit().unwrap();
        let old = store.head_sha().unwrap();
        seed_plan(&mut store, "v2-plan");
        let mut current = load_plan(&store, "test", "design").unwrap();
        current.frontmatter.title = "Design v2".to_string();
        write_plan(&mut store, "test", "design", &current).unwrap();
        store.commit().unwrap();
        let loaded = load_plan_at(&store, "test", "design", &old).unwrap();
        // Metadata stays current; only the body is historical.
        assert_eq!(loaded.frontmatter.title, "Design v2");
        assert_eq!(loaded.body, "v1-plan\n");
    }

    #[test]
    fn load_plan_at_revision_unknown() {
        let mut store = setup_store();
        seed_plan(&mut store, "body");
        store.commit().unwrap();
        let err = load_plan_at(&store, "test", "design", "mem-nope").unwrap_err();
        assert!(
            matches!(err, Error::Core(CoreError::RevisionUnknown { .. })),
            "got {err:?}"
        );
    }

    #[test]
    fn load_plan_at_missing_at_revision() {
        let mut store = setup_store();
        store.commit().unwrap();
        let pre = store.head_sha().unwrap();
        seed_plan(&mut store, "body");
        store.commit().unwrap();
        let err = load_plan_at(&store, "test", "design", &pre).unwrap_err();
        assert!(
            matches!(err, Error::Core(CoreError::BodyAtRevisionMissing { .. })),
            "got {err:?}"
        );
    }

    const PREVIOUS_PLAN: &str = "\
---
project: rdm
plan: impl-parser
title: \"Ends in a space \\nthen goes on\"
implements: rdm:phase/alpha/phase-3-three
supersedes: rdm:plan/impl-parser-v1
status: approved
created: 2026-03-14
updated: 2026-03-15
---

## Approach

Details.
";

    /// What [`PREVIOUS_PLAN`] holds.
    fn previous_plan() -> Document<Plan> {
        Document {
            frontmatter: Plan {
                project: "rdm".to_string(),
                plan: "impl-parser".to_string(),
                title: "Ends in a space \nthen goes on".to_string(),
                implements: ItemRef::Phase {
                    roadmap: "alpha".to_string(),
                    stem: "phase-3-three".to_string(),
                },
                supersedes: Some(ItemRef::Plan {
                    slug: "impl-parser-v1".to_string(),
                }),
                status: PlanStatus::Approved,
                created: "2026-03-14".parse().unwrap(),
                updated: "2026-03-15".parse().unwrap(),
            },
            body: "## Approach\n\nDetails.\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    /// Stores [`PREVIOUS_PLAN`], a file the previous writer wrote, and
    /// asserts that it is read to [`previous_plan`], that writing what was
    /// read and reading it again gives the same document, and that writing
    /// that a second time leaves the stored bytes as the first write left
    /// them. The file holds no single quotes, so even the first write leaves
    /// it as it was.
    #[test]
    fn a_file_the_previous_writer_wrote_keeps_its_document_through_a_rewrite() {
        let path = crate::kind::plan_path("rdm", "impl-parser");
        let mut store = MemoryStore::new();
        store.write(&path, PREVIOUS_PLAN.to_string()).unwrap();

        let loaded = load_plan(&store, "rdm", "impl-parser").unwrap();
        assert_eq!(loaded, previous_plan(), "as the previous writer left it");

        write_plan(&mut store, "rdm", "impl-parser", &loaded).unwrap();
        let first = store.read(&path).unwrap();
        let reloaded = load_plan(&store, "rdm", "impl-parser").unwrap();
        assert_eq!(reloaded, previous_plan(), "once rewritten\n{first}");

        write_plan(&mut store, "rdm", "impl-parser", &reloaded).unwrap();
        assert_eq!(store.read(&path).unwrap(), first, "written a second time");
    }

    /// The plan kind's typed-view readers: [`list_plans`] and
    /// [`PlansByItem`], over plans written as typed views.
    /// The `test` project with roadmap `auth` (phase 2 `phase-2-ship`),
    /// the item a plan below implements.
    fn store_with_phase() -> MemoryStore {
        let mut store = setup_store();
        rdm_ext_roadmaps::io::write_roadmap(
            &mut store,
            "test",
            "auth",
            &Document {
                frontmatter: Roadmap {
                    project: "test".to_string(),
                    roadmap: "auth".to_string(),
                    title: "Auth".to_string(),
                    phases: vec!["phase-2-ship".to_string()],
                    dependencies: None,
                    priority: None,
                    tags: None,
                },
                body: String::new(),
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            },
        )
        .unwrap();
        rdm_ext_roadmaps::io::write_phase(
            &mut store,
            "test",
            "auth",
            "phase-2-ship",
            &Document {
                frontmatter: Phase {
                    phase: 2,
                    title: "Ship".to_string(),
                    status: PhaseStatus::NotStarted,
                    tags: None,
                    completed: None,
                    commit: None,
                    review_sha: None,
                    review_branch: None,
                    started_head: None,
                    difficulty: None,
                    model: None,
                    blocked_reason: None,
                    gate_override: None,
                },
                body: String::new(),
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            },
        )
        .unwrap();
        store
    }

    fn task_ref() -> ItemRef {
        ItemRef::Task {
            slug: "fix-login".to_string(),
        }
    }

    /// Writes draft plan `slug` implementing `implements`, as stored.
    fn create(store: &mut MemoryStore, slug: &str, implements: ItemRef) -> Result<()> {
        let day = jiff::civil::date(2026, 7, 1);
        write_plan(
            store,
            "test",
            slug,
            &Document {
                frontmatter: Plan {
                    project: "test".to_string(),
                    plan: slug.to_string(),
                    title: "A plan".to_string(),
                    implements,
                    supersedes: None,
                    status: PlanStatus::Draft,
                    created: day,
                    updated: day,
                },
                body: "## Approach\n\nDetails.\n".to_string(),
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            },
        )
    }

    #[test]
    fn list_plans_missing_dir_is_empty() {
        let store = store_with_phase();
        assert!(list_plans(&store, "test").unwrap().is_empty());
    }

    #[test]
    fn list_plans_is_slug_sorted() {
        let mut store = store_with_phase();
        for slug in ["zz-last", "aa-first", "mm-middle"] {
            create(&mut store, slug, task_ref()).unwrap();
        }
        let slugs: Vec<String> = list_plans(&store, "test")
            .unwrap()
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert_eq!(slugs, ["aa-first", "mm-middle", "zz-last"]);
    }

    /// The slugs of the plans implementing `item`, as listed.
    fn implementing(store: &MemoryStore, item: &ItemRef) -> Vec<String> {
        PlansByItem::read(crate::test_kinds(), store, "test")
            .unwrap()
            .implementing(item)
            .unwrap()
            .iter()
            .map(|(slug, _)| slug.clone())
            .collect()
    }

    fn auth_phase(stem: &str) -> ItemRef {
        ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: stem.to_string(),
        }
    }

    #[test]
    fn plans_by_item_matches_across_numeric_and_canonical_stems() {
        let mut store = store_with_phase();
        // Stored in the numeric form...
        create(&mut store, "impl-numeric", auth_phase("2")).unwrap();
        // ...and via the canonical form.
        create(&mut store, "impl-canonical", auth_phase("phase-2-ship")).unwrap();
        // A plan on an unrelated item must not match.
        create(&mut store, "impl-login", task_ref()).unwrap();

        for query in ["2", "phase-2-ship"] {
            assert_eq!(
                implementing(&store, &auth_phase(query)),
                ["impl-canonical", "impl-numeric"],
                "query {query}"
            );
        }
        assert_eq!(implementing(&store, &task_ref()), ["impl-login"]);
    }

    #[test]
    fn plans_by_item_is_empty_for_an_unimplemented_item() {
        let mut store = store_with_phase();
        create(&mut store, "impl-login", task_ref()).unwrap();
        assert!(implementing(&store, &auth_phase("phase-2-ship")).is_empty());
    }
}
