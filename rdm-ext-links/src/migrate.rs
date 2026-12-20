//! `rdm migrate links`: respell a whole plan repo's bare references as
//! `rdm:` links.
//!
//! The reference fields are the top-level frontmatter keys each registered
//! kind declares (see [`rdm_core::kind::ReferenceField`]): for rdm's own
//! kinds, a roadmap's `phases` and `dependencies` (active and archived
//! roadmaps), a plan's `implements` and `supersedes`, and a review's
//! `implements`.
//!
//! The migration is surgical: each document is respelled by
//! [`rdm_core::kernel::migrate::respell`], which changes the bare entries where
//! they are written and nothing else, leaves an entry no link spells and an
//! entry already written as an `rdm:` link alone — which is also why a
//! second run finds nothing to do — and reports a bare entry whose value is
//! read in more than one place ([`LinkMigration::skipped`]) instead of
//! respelling it.

use semver::Version;

use rdm_core::error::Result;
use rdm_core::kind::KindRegistry;
use rdm_core::store::{RelPath, Store};

pub use rdm_core::kernel::migrate::SkipReason;

/// One document a link migration respells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigratedDocument {
    /// The document's path in the plan repo.
    pub path: RelPath,
    /// The project the document belongs to.
    pub project: String,
    /// The name of the document's kind: `roadmap`, `plan` or `review`.
    pub kind: &'static str,
    /// The document's ID: the roadmap slug, plan slug or review id.
    pub id: String,
    /// The reference fields respelled in it, in the order they are written.
    pub fields: Vec<&'static str>,
}

/// One bare reference a link migration leaves as written, to be respelled
/// by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedReference {
    /// The document's path in the plan repo.
    pub path: RelPath,
    /// The project the document belongs to.
    pub project: String,
    /// The name of the document's kind.
    pub kind: &'static str,
    /// The document's ID.
    pub id: String,
    /// The reference field the entry is in.
    pub field: &'static str,
    /// The entry's bare value, as read.
    pub value: String,
    /// Why it is left.
    pub reason: SkipReason,
}

/// What a link migration changes: the documents it respells and the
/// `min_rdm_version` it raises `rdm.toml` to — and the bare references it
/// leaves for a hand edit.
#[derive(Debug, Clone)]
pub struct LinkMigration {
    /// Every document respelled, projects in name order and, within a
    /// project, kind by kind in registration order (roadmaps, archived
    /// roadmaps, plans and reviews), each in name order.
    pub documents: Vec<MigratedDocument>,
    /// Every bare reference left as written because respelling it in place
    /// is not safe, in the order of [`documents`](Self::documents) and,
    /// within a document, in file order. A document may have entries here
    /// and none respelled. They change nothing, so a second run reports
    /// them again.
    pub skipped: Vec<SkippedReference>,
    /// The `min_rdm_version` `rdm.toml` is raised to, when it is raised: an
    /// entry of a field declaring
    /// [`link_floor`](rdm_core::kind::ReferenceField::link_floor) (a roadmap's)
    /// is respelled and the declared value is lower than the first release
    /// that reads link-spelled roadmaps.
    pub min_rdm_version: Option<Version>,
    /// The new text of each of `documents`, in the same order.
    texts: Vec<String>,
    /// The new text of `rdm.toml`, when it is raised.
    config: Option<String>,
}

impl LinkMigration {
    /// Whether the migration changes nothing. A migration that only
    /// [skips](Self::skipped) references changes nothing.
    pub fn is_empty(&self) -> bool {
        self.documents.is_empty() && self.config.is_none()
    }
}

/// Works out what [`migrate_links`] would change in the plan repo behind
/// `store`, writing nothing.
///
/// Every document of every kind registered in `kinds` that declares a reference field
/// is read — in every layout of its kind, an archived roadmap after the
/// active ones — checked with its kind's typed view, and respelled.
///
/// # Errors
///
/// Returns [`Error::Io`](rdm_core::error::Error::Io) if a document cannot be
/// read, [`Error::FrontmatterMissing`](rdm_core::error::Error::FrontmatterMissing)
/// or [`Error::FrontmatterParse`](rdm_core::error::Error::FrontmatterParse) if a
/// roadmap, plan or review does not parse, and — only when a link-floor
/// field would be respelled —
/// [`Error::LinksFloorConfigParse`](rdm_core::error::Error::LinksFloorConfigParse)
/// if `rdm.toml` is not valid TOML or
/// [`Error::InvalidConfigValue`](rdm_core::error::Error::InvalidConfigValue) if
/// its `min_rdm_version` is malformed.
pub fn plan_link_migration(kinds: &KindRegistry, store: &impl Store) -> Result<LinkMigration> {
    let mut documents = Vec::new();
    let mut texts = Vec::new();
    let mut skipped = Vec::new();
    let mut raises_floor = false;
    for project in rdm_core::ops::project::list_projects(store)? {
        let mut found = Vec::new();
        for kind in kinds.kinds().filter(|kind| !kind.references().is_empty()) {
            // Every layout of the kind: an archived roadmap after the
            // active ones.
            for document in kinds.enumerate(store, kind.name(), None, &[("project", &project)])? {
                found.push((kind, document));
            }
        }
        for (kind, document) in found {
            let path = document.path;
            let content = store.read(&path)?;
            if let Some(check) = kind.view_check() {
                check(&path, &content).map_err(rdm_core::kernel::Error::ViewRefused)?;
            }
            let respelling =
                rdm_core::kernel::migrate::respell(kinds, &document.at, &path, &content)?;
            let id = document.at.id().to_string();
            skipped.extend(
                respelling
                    .skipped
                    .into_iter()
                    .map(|(field, value, reason)| SkippedReference {
                        path: path.clone(),
                        project: project.clone(),
                        kind: kind.name(),
                        id: id.clone(),
                        field,
                        value,
                        reason,
                    }),
            );
            if let Some(text) = respelling.text {
                raises_floor |= respelling.raises_floor;
                documents.push(MigratedDocument {
                    path,
                    project: project.clone(),
                    kind: kind.name(),
                    id,
                    fields: respelling.fields,
                });
                texts.push(text);
            }
        }
    }
    let config = if raises_floor {
        rdm_core::io::links_floor_raise(store)?
    } else {
        None
    };
    Ok(LinkMigration {
        documents,
        skipped,
        min_rdm_version: config
            .as_ref()
            .map(|_| rdm_core::config::links_min_rdm_version()),
        texts,
        config,
    })
}

/// Respells every bare reference in the plan repo behind `store` as an
/// `rdm:` link, staging each changed document — and `rdm.toml`, when a
/// link-floor field is respelled and its `min_rdm_version` must rise —
/// through `store`, and returns what it changed.
///
/// Only the reference entries change; see the [module docs](self). A repo
/// with nothing to respell stages nothing. The references left as written
/// are reported in [`LinkMigration::skipped`], not staged.
///
/// # Errors
///
/// Returns every error [`plan_link_migration`] does, before anything is
/// staged, and [`Error::Io`](rdm_core::error::Error::Io) if staging a write
/// fails.
pub fn migrate_links(kinds: &KindRegistry, store: &mut impl Store) -> Result<LinkMigration> {
    let migration = plan_link_migration(kinds, store)?;
    if let Some(config) = &migration.config {
        store.write(&rdm_core::paths::config_path(), config.clone())?;
    }
    for (doc, text) in migration.documents.iter().zip(&migration.texts) {
        store.write(&doc.path, text.clone())?;
    }
    Ok(migration)
}
