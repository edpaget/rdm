//! [`ItemRef`]: rdm's typed view of a reference to a roadmap, phase, task or
//! implementation plan.
//!
//! An `rdm:` link names any registered kind of document as a generic
//! [`DocRef`]; domain code that only deals with the four plan-item kinds
//! narrows one to an `ItemRef` with [`ItemRef::from_doc_ref`] and matches on
//! it, and turns it back into a `DocRef` with [`ItemRef::doc_ref`]. A review
//! target is an `ItemRef` or a code change
//! ([`ReviewTarget`](crate::model::ReviewTarget)).
//!
//! [`ItemKind`] names the kind of plan item a JSON view or a search hit is.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::model::{ParseError, ReviewTargetKind};
use crate::vocabulary::{ACTIVE, PHASE, PLAN, ROADMAP, TASK};
use rdm_kernel::kind::{AliasForm, DocRef, KindRegistry};

/// A reference to a roadmap, phase, task or implementation plan.
///
/// Serialized as a tagged mapping keyed on `kind` (`roadmap` | `phase` |
/// `task` | `plan`), the same mapping a review stores as its `target`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ItemRef {
    /// A whole roadmap.
    Roadmap {
        /// Roadmap slug.
        roadmap: String,
    },
    /// A single phase within a roadmap.
    Phase {
        /// Roadmap slug the phase belongs to.
        roadmap: String,
        /// Phase file stem (e.g. `phase-1-design`), or a phase number not
        /// yet resolved against the roadmap's phases.
        stem: String,
    },
    /// A standalone task.
    Task {
        /// Task slug.
        slug: String,
    },
    /// An implementation plan for a phase or task.
    Plan {
        /// Plan slug.
        slug: String,
    },
}

impl ItemRef {
    /// Renders the reference in the CLI's `<kind>/<id>` syntax:
    /// `roadmap/<slug>`, `phase/<roadmap-slug>/<stem>`, `task/<slug>` or
    /// `plan/<slug>`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::item_ref::ItemRef;
    ///
    /// let task = ItemRef::Task { slug: "fix-login".into() };
    /// assert_eq!(task.label(), "task/fix-login");
    /// assert_eq!(task.to_string(), "task/fix-login");
    /// ```
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            ItemRef::Roadmap { roadmap } => format!("{ROADMAP}/{roadmap}"),
            ItemRef::Phase { roadmap, stem } => format!("{PHASE}/{roadmap}/{stem}"),
            ItemRef::Task { slug } => format!("{TASK}/{slug}"),
            ItemRef::Plan { slug } => format!("{PLAN}/{slug}"),
        }
    }

    /// Renders a roadmap, phase, or task in the item-reference grammar: a
    /// bare `<roadmap>`, `<roadmap>/<stem>`, or `task/<slug>`.
    ///
    /// This is the grammar `rdm worktree` accepts and the `ref` field of
    /// item JSON, as distinct from [`Self::label`]'s kind-prefixed grammar.
    /// A plan is not an item and returns `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::item_ref::ItemRef;
    ///
    /// let phase = ItemRef::Phase {
    ///     roadmap: "alpha".into(),
    ///     stem: "phase-1-setup".into(),
    /// };
    /// assert_eq!(phase.item_ref().as_deref(), Some("alpha/phase-1-setup"));
    /// assert_eq!(ItemRef::Plan { slug: "p".into() }.item_ref(), None);
    /// ```
    #[must_use]
    pub fn item_ref(&self) -> Option<String> {
        match self {
            ItemRef::Roadmap { roadmap } => Some(roadmap.clone()),
            ItemRef::Phase { roadmap, stem } => Some(format!("{roadmap}/{stem}")),
            ItemRef::Task { slug } => Some(format!("task/{slug}")),
            ItemRef::Plan { .. } => None,
        }
    }

    /// The reference's kind discriminant.
    #[must_use]
    pub fn kind(&self) -> ReviewTargetKind {
        match self {
            ItemRef::Roadmap { .. } => ReviewTargetKind::Roadmap,
            ItemRef::Phase { .. } => ReviewTargetKind::Phase,
            ItemRef::Task { .. } => ReviewTargetKind::Task,
            ItemRef::Plan { .. } => ReviewTargetKind::Plan,
        }
    }

    /// The generic reference to the same document.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::item_ref::ItemRef;
    /// use rdm_kernel::kind::DocRef;
    ///
    /// let phase = ItemRef::Phase { roadmap: "a".into(), stem: "phase-1-x".into() };
    /// assert_eq!(phase.doc_ref(), DocRef::new("phase", "a/phase-1-x"));
    /// assert_eq!(ItemRef::from_doc_ref(&phase.doc_ref()), Some(phase));
    /// ```
    #[must_use]
    pub fn doc_ref(&self) -> DocRef {
        match self {
            ItemRef::Roadmap { roadmap } => DocRef::new(ROADMAP, roadmap.clone()),
            ItemRef::Phase { roadmap, stem } => DocRef::new(PHASE, format!("{roadmap}/{stem}")),
            ItemRef::Task { slug } => DocRef::new(TASK, slug.clone()),
            ItemRef::Plan { slug } => DocRef::new(PLAN, slug.clone()),
        }
    }

    /// The typed view of `doc`, or `None` when it names a kind other than
    /// roadmap, phase, task or plan, or an ID that kind's shape does not
    /// take.
    ///
    /// This is the item-reference grammar itself, read with no registry: a
    /// roadmap, task or plan ID is one non-empty segment, and a phase ID is
    /// two (`<roadmap>/<stem>`).
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::item_ref::ItemRef;
    /// use rdm_kernel::kind::DocRef;
    ///
    /// assert_eq!(
    ///     ItemRef::from_doc_ref(&DocRef::new("task", "fix")),
    ///     Some(ItemRef::Task { slug: "fix".into() })
    /// );
    /// assert_eq!(ItemRef::from_doc_ref(&DocRef::new("task", "a/b")), None);
    /// assert_eq!(ItemRef::from_doc_ref(&DocRef::new("phase", "a/")), None);
    /// assert_eq!(ItemRef::from_doc_ref(&DocRef::new("review", "r1")), None);
    /// ```
    #[must_use]
    pub fn from_doc_ref(doc: &DocRef) -> Option<ItemRef> {
        let segment =
            |value: &str| (!value.is_empty() && !value.contains('/')).then(|| value.to_string());
        let id = doc.id();
        Some(match doc.kind() {
            ROADMAP => ItemRef::Roadmap {
                roadmap: segment(id)?,
            },
            PHASE => {
                let (roadmap, stem) = id.split_once('/')?;
                ItemRef::Phase {
                    roadmap: segment(roadmap)?,
                    stem: segment(stem)?,
                }
            }
            TASK => ItemRef::Task { slug: segment(id)? },
            PLAN => ItemRef::Plan { slug: segment(id)? },
            _ => return None,
        })
    }

    /// The item an `rdm:<kind>/<id>` URI names, by [`from_doc_ref`]'s
    /// grammar, or `None` when it names no roadmap, phase, task or plan.
    ///
    /// [`from_doc_ref`]: ItemRef::from_doc_ref
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::item_ref::ItemRef;
    ///
    /// assert_eq!(
    ///     ItemRef::from_uri("rdm:phase/auth/phase-1-design").map(|item| item.label()),
    ///     Some("phase/auth/phase-1-design".to_string())
    /// );
    /// assert_eq!(ItemRef::from_uri("task/fix"), None);
    /// assert_eq!(ItemRef::from_uri("rdm:src/main.rs"), None);
    /// ```
    #[must_use]
    pub fn from_uri(uri: &str) -> Option<ItemRef> {
        let (kind, id) = uri.strip_prefix("rdm:")?.split_once('/')?;
        ItemRef::from_doc_ref(&DocRef::new(kind, id))
    }
}

impl fmt::Display for ItemRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

/// Folds an [`ItemRef`] to the form references compare in, resolving a
/// numeric phase identifier (`phase/auth/2`), or a legacy
/// `phase-<n>-<slug>` one naming a bare `<slug>` phase, to the roadmap's
/// canonical stem through the phase kind's aliases in `kinds`
/// ([`resolve_phase_stem_in`]).
///
/// Mirrors `rdm_ext_links::ops::backlinks`'s own normalization policy so
/// `phase/auth/2` and `phase/auth/phase-2-ship` are one target. An
/// unresolvable roadmap or phase number folds to the input unchanged — it
/// simply will not equal a canonical stem. Every other kind is returned as
/// it is.
///
/// # Errors
///
/// Returns an error only for a genuine store failure while resolving a
/// numeric phase stem — see [`resolve_phase_stem_in`].
pub fn canonical_item_ref(
    kinds: &KindRegistry,
    store: &impl rdm_kernel::store::Store,
    project: &str,
    item: &ItemRef,
) -> crate::error::Result<ItemRef> {
    match item {
        ItemRef::Phase { roadmap, stem } => {
            match resolve_phase_stem_in(kinds, store, project, roadmap, stem)? {
                Ok(resolved) => Ok(ItemRef::Phase {
                    roadmap: roadmap.clone(),
                    stem: resolved,
                }),
                Err(_) => Ok(item.clone()),
            }
        }
        other => Ok(other.clone()),
    }
}

/// The file stem phase identifier `identifier` of roadmap `roadmap` names,
/// resolved through the `stem` aliases the phase kind of `kinds` declares
/// over its active layout ([`KindRegistry::resolve_alias`]): a phase
/// number by the phase whose `phase:` field holds it, a legacy
/// `phase-<n>-<slug>` stem by the file stored under it, else the bare
/// `<slug>`; any other identifier is itself. When the identifier is a
/// number and the roadmap does not exist, or no phase of it holds the
/// number, the inner `Err` is the document that is missing: the roadmap, or
/// the phase as named.
///
/// A store read, never an operation call.
///
/// # Errors
///
/// A store failure, or a phase document of the roadmap that does not pass
/// the phase kind's view check, while a number is resolved.
pub fn resolve_phase_stem_in(
    kinds: &KindRegistry,
    store: &impl rdm_kernel::store::Store,
    project: &str,
    roadmap: &str,
    identifier: &str,
) -> crate::error::Result<Result<String, DocRef>> {
    match crate::vocabulary::phase_stem_alias_form(identifier) {
        None => return Ok(Ok(identifier.to_string())),
        Some(AliasForm::U32 { .. }) => {
            let exists = kinds
                .path(
                    ROADMAP,
                    ACTIVE,
                    &[("project", project), ("roadmap", roadmap)],
                )
                .is_some_and(|path| store.exists(&path));
            if !exists {
                return Ok(Err(DocRef::new(ROADMAP, roadmap)));
            }
        }
        Some(AliasForm::NumberedPrefix { .. }) => {}
    }
    let resolved = kinds.resolve_alias(
        store,
        PHASE,
        ACTIVE,
        &[("project", project), ("roadmap", roadmap)],
        "stem",
        identifier,
    )?;
    Ok(resolved.ok_or_else(|| DocRef::new(PHASE, format!("{roadmap}/{identifier}"))))
}

/// The kind of plan item: the `kind` a roadmap, phase or task JSON view
/// carries, and the kinds a search can be restricted to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ItemKind {
    /// A roadmap.
    Roadmap,
    /// A roadmap phase.
    Phase,
    /// A standalone task.
    Task,
    /// A document review.
    Review,
}

impl fmt::Display for ItemKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ItemKind::Roadmap => write!(f, "roadmap"),
            ItemKind::Phase => write!(f, "phase"),
            ItemKind::Task => write!(f, "task"),
            ItemKind::Review => write!(f, "review"),
        }
    }
}

impl FromStr for ItemKind {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "roadmap" => Ok(ItemKind::Roadmap),
            "phase" => Ok(ItemKind::Phase),
            "task" => Ok(ItemKind::Task),
            "review" => Ok(ItemKind::Review),
            other => Err(ParseError::new(
                "item kind",
                other,
                "roadmap, phase, task, or review",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_kind_from_str_round_trips_and_rejects_unknown() {
        for kind in [
            ItemKind::Roadmap,
            ItemKind::Phase,
            ItemKind::Task,
            ItemKind::Review,
        ] {
            assert_eq!(kind.to_string().parse::<ItemKind>().unwrap(), kind);
        }
        let err = "bogus".parse::<ItemKind>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid item kind: 'bogus' (expected roadmap, phase, task, or review)"
        );
    }

    fn every_variant() -> [ItemRef; 4] {
        [
            ItemRef::Roadmap {
                roadmap: "auth".to_string(),
            },
            ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            },
            ItemRef::Task {
                slug: "fix".to_string(),
            },
            ItemRef::Plan {
                slug: "p".to_string(),
            },
        ]
    }

    #[test]
    fn doc_ref_and_from_doc_ref_round_trip() {
        for item in every_variant() {
            let doc = item.doc_ref();
            assert_eq!(doc.label(), item.label());
            assert_eq!(ItemRef::from_doc_ref(&doc), Some(item));
        }
    }

    #[test]
    fn from_doc_ref_refuses_every_other_kind_and_a_malformed_id() {
        for doc in [
            DocRef::new("review", "2026-12-11-1200-abcd"),
            DocRef::new("run", "2026-12-11-1200-abcd"),
            DocRef::new("widget", "a"),
            DocRef::new("change", "a"),
            DocRef::new("task", "a/b"),
            DocRef::new("phase", "a"),
            DocRef::new("roadmap", ""),
        ] {
            assert_eq!(ItemRef::from_doc_ref(&doc), None, "{doc}");
        }
    }

    #[test]
    fn serializes_as_the_tagged_target_mapping() {
        let yaml: Vec<String> = every_variant()
            .iter()
            .map(|item| rdm_kernel::frontmatter::to_string(item).unwrap())
            .collect();
        assert_eq!(
            yaml,
            [
                "kind: roadmap\nroadmap: auth\n",
                "kind: phase\nroadmap: auth\nstem: phase-1-design\n",
                "kind: task\nslug: fix\n",
                "kind: plan\nslug: p\n",
            ]
        );
        for (item, text) in every_variant().iter().zip(&yaml) {
            assert_eq!(
                &rdm_kernel::frontmatter::from_frontmatter::<ItemRef>(text).unwrap(),
                item
            );
        }
    }
}
