//! The names rdm's reference grammar and its kinds' declarations agree on,
//! with no kind declared.
//!
//! A kind is declared by the extension that owns it; whatever two of them —
//! or the item-reference grammar ([`crate::item_ref`]) and a kind — must
//! spell alike lives here: the kind names, the layout names, the
//! `implements` relation, the reserved `change` name and roadmap slugs, and
//! the phase kind's two `stem` alias forms. [`base_registry`] is the
//! registry every host builder starts from: it declares no kind and
//! reserves [`CHANGE`].

use std::sync::LazyLock;

use rdm_kernel::kind::{AliasForm, KindRegistry};

/// The roadmap kind's name.
pub const ROADMAP: &str = "roadmap";
/// The phase kind's name.
pub const PHASE: &str = "phase";
/// The task kind's name.
pub const TASK: &str = "task";
/// The implementation-plan kind's name.
pub const PLAN: &str = "plan";
/// The review kind's name.
pub const REVIEW: &str = "review";

/// The layout of every kind's live documents.
pub const ACTIVE: &str = "active";
/// The layout of archived roadmaps and their phases.
pub const ARCHIVE: &str = "archive";

/// The `implements` reference field of plans and reviews, and the relation
/// its entries express.
pub const IMPLEMENTS: &str = "implements";

/// The name reserved for code-change review targets (`change/<sha>`): never
/// a kind, so never a link.
pub const CHANGE: &str = "change";

/// What [`CHANGE`] names, for a link that names it.
pub const CHANGE_NOTE: &str = "a change/<sha> review target, not a linkable document — link the commit with rdm:src@<sha>, or code at it with rdm:src/<path>@<sha>";

/// Roadmap slugs reserved for rdm's own use — never a valid roadmap slug.
///
/// `task` is the `task/<slug>` item-reference prefix (`rdm worktree`,
/// `rdm review --on task/<slug>`); `plan` is the implementation-plan
/// reference kind (`rdm:plan/<slug>`, `rdm review --on plan/<slug>`); `src` is
/// the `rdm:src/` code-link and `rdm:src@<sha>` commit-link prefix; `change` is the code-change review-target kind
/// (`rdm review --on change/<sha>`), which is deliberately *not* a link kind
/// (see [`CHANGE`]). They are part of the roadmap kind's ID grammar, which
/// item-reference parsing and `rdm verify` read too; creating a roadmap
/// refuses them.
pub const RESERVED_ROADMAP_SLUGS: &[&str] = &["task", "plan", "src", "change"];

/// Whether `slug` is reserved and therefore invalid as a roadmap slug.
#[must_use]
pub fn is_reserved_roadmap_slug(slug: &str) -> bool {
    RESERVED_ROADMAP_SLUGS.contains(&slug)
}

/// The phase kind's numeric `stem` alias: a phase number stands for the
/// phase whose `phase:` field holds it.
pub const PHASE_NUMBER: AliasForm = AliasForm::U32 { field: "phase" };

/// The phase kind's legacy `stem` alias: a `phase-<n>-<slug>` stem stands
/// for the phase stored under it, else for the bare `<slug>` phase.
pub const PHASE_LEGACY: AliasForm = AliasForm::NumberedPrefix { prefix: "phase-" };

/// The `<slug>` a legacy `phase-<n>-<slug>` phase stem stands for, or `None`
/// when `stem` is not spelled that way: the remainder of [`PHASE_LEGACY`]
/// ([`AliasForm::remainder`]), so nothing else spells the prefix.
///
/// # Examples
///
/// ```
/// use rdm_core::vocabulary::legacy_phase_remainder;
///
/// assert_eq!(legacy_phase_remainder("phase-3-ship"), Some("ship"));
/// assert_eq!(legacy_phase_remainder("ship"), None);
/// assert_eq!(legacy_phase_remainder("3"), None);
/// ```
#[must_use]
pub fn legacy_phase_remainder(stem: &str) -> Option<&str> {
    PHASE_LEGACY.remainder(stem)
}

/// The form of the phase `stem` alias `identifier` is spelled in —
/// [`PHASE_NUMBER`] for a phase number, [`PHASE_LEGACY`] for a legacy
/// `phase-<n>-<slug>` stem — or `None` for an identifier that stands for
/// itself. Pure over the two forms: no registry is read.
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::AliasForm;
/// use rdm_core::vocabulary::phase_stem_alias_form;
///
/// assert!(matches!(phase_stem_alias_form("3"), Some(AliasForm::U32 { .. })));
/// assert!(matches!(
///     phase_stem_alias_form("phase-3-ship"),
///     Some(AliasForm::NumberedPrefix { .. })
/// ));
/// assert_eq!(phase_stem_alias_form("ship"), None);
/// ```
#[must_use]
pub fn phase_stem_alias_form(identifier: &str) -> Option<AliasForm> {
    [PHASE_NUMBER, PHASE_LEGACY]
        .into_iter()
        .find(|form| form.matches(identifier))
}

static BASE: LazyLock<KindRegistry> = LazyLock::new(|| {
    let mut registry = KindRegistry::new();
    registry
        .reserve(CHANGE, CHANGE_NOTE)
        .expect("an empty registry reserves change");
    registry
});

/// The registry every host builder starts from: it declares no kind and
/// reserves [`CHANGE`]. The kinds are registered on top of it by their
/// extensions.
///
/// # Examples
///
/// ```
/// use rdm_core::vocabulary::{CHANGE, base_registry};
///
/// assert_eq!(base_registry().kinds().count(), 0);
/// assert!(base_registry().reserved(CHANGE).is_some());
/// ```
#[must_use]
pub fn base_registry() -> &'static KindRegistry {
    &BASE
}
