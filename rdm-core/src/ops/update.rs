//! Request types for the mutating `update` operations.
//!
//! These collapse the per-field "a value **or** its `clear_*` flag" protocol
//! that the CLI and server each hand-rolled (reject-both, then map to a
//! sentinel) into three small types whose [`from_args`](BodyUpdate::from_args)
//! constructors validate the mutually-exclusive flags **once** and return a
//! matchable [`Error::ConflictingUpdate`].

use crate::error::{Error, Result};
use crate::model::{Difficulty, GateOverride, ModelTier, Priority};
use rdm_kernel::tags::{normalize_optional_tags, normalize_tags};

/// How an update should treat a document's markdown body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyUpdate {
    /// Leave the existing body unchanged.
    Keep,
    /// Replace the body with this content. An empty string here is only
    /// honored when the existing body is also empty; otherwise the op rejects
    /// it with [`Error::BodyClobberRefused`]. Use [`BodyUpdate::Clear`] to
    /// confirm emptying a non-empty body.
    Set(String),
    /// Clear the body (set it to empty), confirming the clobber of any
    /// existing content.
    Clear,
}

impl BodyUpdate {
    /// Builds a [`BodyUpdate`] from a frontend's `body` value and `clear` flag.
    ///
    /// `Some(b)` → [`Set`](BodyUpdate::Set); `clear` → [`Clear`](BodyUpdate::Clear);
    /// neither → [`Keep`](BodyUpdate::Keep).
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConflictingUpdate`] if both `body` and `clear` are set.
    pub fn from_args(body: Option<String>, clear: bool) -> Result<Self> {
        match (body, clear) {
            (Some(_), true) => Err(Error::ConflictingUpdate {
                field: "body".to_string(),
            }),
            (Some(b), false) => Ok(BodyUpdate::Set(b)),
            (None, true) => Ok(BodyUpdate::Clear),
            (None, false) => Ok(BodyUpdate::Keep),
        }
    }

    /// Applies this update to a document's `body` in place.
    ///
    /// # Errors
    ///
    /// Returns [`Error::BodyClobberRefused`] when [`Set`](BodyUpdate::Set) would
    /// replace a non-empty body with an empty string (use
    /// [`Clear`](BodyUpdate::Clear) to confirm that).
    pub fn apply(self, body: &mut String) -> Result<()> {
        match self {
            BodyUpdate::Keep => {}
            BodyUpdate::Clear => body.clear(),
            BodyUpdate::Set(new) => {
                if new.is_empty() && !body.is_empty() {
                    return Err(Error::BodyClobberRefused);
                }
                *body = new;
            }
        }
        Ok(())
    }
}

/// How an update should treat a document's required `title`.
///
/// Unlike [`BodyUpdate`], there is no `Clear` variant: a title is required on
/// roadmaps, phases, and tasks and so can never be emptied. The rename is
/// applied in place — the slug/stem/number that identifies the document is
/// never touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TitleUpdate {
    /// Leave the existing title unchanged.
    Keep,
    /// Replace the title with this value. An empty or whitespace-only string is
    /// rejected with [`Error::EmptyTitle`]; otherwise the value is stored
    /// verbatim (matching how the `create` ops record titles).
    Set(String),
}

impl TitleUpdate {
    /// Builds a [`TitleUpdate`] from a frontend's optional `title` value.
    ///
    /// `Some(t)` → [`Set`](TitleUpdate::Set); `None` → [`Keep`](TitleUpdate::Keep).
    /// Infallible: unlike the body/tags/priority protocols there is no competing
    /// `clear_title` flag, so there is nothing to reject here — an empty value is
    /// caught later by [`apply`](TitleUpdate::apply).
    #[must_use]
    pub fn from_args(title: Option<String>) -> Self {
        match title {
            Some(t) => TitleUpdate::Set(t),
            None => TitleUpdate::Keep,
        }
    }

    /// Applies this update to a document's `title` in place.
    ///
    /// # Errors
    ///
    /// Returns [`Error::EmptyTitle`] when [`Set`](TitleUpdate::Set) carries an
    /// empty or whitespace-only string — titles are required and cannot be
    /// cleared.
    pub fn apply(self, title: &mut String) -> Result<()> {
        match self {
            TitleUpdate::Keep => {}
            TitleUpdate::Set(new) => {
                if new.trim().is_empty() {
                    return Err(Error::EmptyTitle);
                }
                *title = new;
            }
        }
        Ok(())
    }
}

/// How an update should treat a document's tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagsUpdate {
    /// Leave the existing tags unchanged.
    Keep,
    /// Replace the tags with this list. The list is normalized with
    /// [`normalize_tags`] first; a list that normalizes to empty clears them.
    Set(Vec<String>),
    /// Clear all tags.
    Clear,
    /// Edit the current tags incrementally: remove every tag named in
    /// `remove`, then append each tag in `add` not already present. Tags named
    /// in neither list — including ones a workflow reserves by convention,
    /// such as `depends-unlanded` — are left untouched. Both lists are
    /// normalized with [`normalize_tags`]; removing the last tag leaves the
    /// item with no tags.
    Edit {
        /// Tags to append (if absent).
        add: Vec<String>,
        /// Tags to remove (if present). Removals apply before additions.
        remove: Vec<String>,
    },
}

impl TagsUpdate {
    /// Builds a [`TagsUpdate`] from a frontend's `tags` value and `clear` flag.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConflictingUpdate`] if both `tags` and `clear` are set.
    pub fn from_args(tags: Option<Vec<String>>, clear: bool) -> Result<Self> {
        match (tags, clear) {
            (Some(_), true) => Err(Error::ConflictingUpdate {
                field: "tags".to_string(),
            }),
            (Some(t), false) => Ok(TagsUpdate::Set(t)),
            (None, true) => Ok(TagsUpdate::Clear),
            (None, false) => Ok(TagsUpdate::Keep),
        }
    }

    /// Builds a [`TagsUpdate`] from a frontend's whole-list `tags` value and
    /// its incremental `add` / `remove` lists.
    ///
    /// `Some(t)` → [`Set`](TagsUpdate::Set); a non-empty `add` or `remove` →
    /// [`Edit`](TagsUpdate::Edit); neither → [`Keep`](TagsUpdate::Keep).
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConflictingUpdate`] if `tags` is given together with a
    /// non-empty `add` or `remove`: replacing the whole list and editing it
    /// are contradictory.
    pub fn from_parts(
        tags: Option<Vec<String>>,
        add: Vec<String>,
        remove: Vec<String>,
    ) -> Result<Self> {
        let editing = !add.is_empty() || !remove.is_empty();
        match (tags, editing) {
            (Some(_), true) => Err(Error::ConflictingUpdate {
                field: "tags".to_string(),
            }),
            (Some(t), false) => Ok(TagsUpdate::Set(t)),
            (None, true) => Ok(TagsUpdate::Edit { add, remove }),
            (None, false) => Ok(TagsUpdate::Keep),
        }
    }

    /// Applies this update to a document's optional `tags` in place. Every
    /// written list is normalized with [`normalize_tags`], and a list that ends
    /// up empty is stored as `None`, matching the historical behavior.
    ///
    /// Public so the tasks extension (`rdm_ext_tasks::ops`) applies a task's
    /// tag update exactly as the phase and roadmap writes in the roadmaps extension do.
    pub fn apply(self, tags: &mut Option<Vec<String>>) {
        match self {
            TagsUpdate::Keep => {}
            TagsUpdate::Clear => *tags = None,
            TagsUpdate::Set(new) => *tags = normalize_optional_tags(Some(new)),
            TagsUpdate::Edit { add, remove } => {
                let remove = normalize_tags(remove);
                let mut current = tags.take().unwrap_or_default();
                current.retain(|t| !remove.iter().any(|r| r == t.trim()));
                current.extend(normalize_tags(add));
                *tags = normalize_optional_tags(Some(current));
            }
        }
    }
}

/// How an update should treat a document's optional priority.
///
/// Used for roadmaps, whose priority is optional. Tasks carry a required
/// priority and so use a plain `Option<Priority>` (set-or-keep) instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriorityUpdate {
    /// Leave the existing priority unchanged.
    Keep,
    /// Set the priority to this value.
    Set(Priority),
    /// Clear the priority (set it to none).
    Clear,
}

impl PriorityUpdate {
    /// Builds a [`PriorityUpdate`] from a frontend's `priority` value and
    /// `clear` flag.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConflictingUpdate`] if both `priority` and `clear` are
    /// set.
    pub fn from_args(priority: Option<Priority>, clear: bool) -> Result<Self> {
        match (priority, clear) {
            (Some(_), true) => Err(Error::ConflictingUpdate {
                field: "priority".to_string(),
            }),
            (Some(p), false) => Ok(PriorityUpdate::Set(p)),
            (None, true) => Ok(PriorityUpdate::Clear),
            (None, false) => Ok(PriorityUpdate::Keep),
        }
    }

    /// Applies this update to a document's optional `priority` in place.
    ///
    /// Public so the roadmaps extension (`rdm_ext_roadmaps::ops`) applies it
    /// to the roadmaps and phases it writes.
    pub fn apply(self, priority: &mut Option<Priority>) {
        match self {
            PriorityUpdate::Keep => {}
            PriorityUpdate::Set(p) => *priority = Some(p),
            PriorityUpdate::Clear => *priority = None,
        }
    }
}

/// How an update should treat a phase's optional difficulty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DifficultyUpdate {
    /// Leave the existing difficulty unchanged.
    #[default]
    Keep,
    /// Set the difficulty to this value.
    Set(Difficulty),
    /// Clear the difficulty (set it to none).
    Clear,
}

impl DifficultyUpdate {
    /// Builds a [`DifficultyUpdate`] from a frontend's `difficulty` value and
    /// `clear` flag.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConflictingUpdate`] if both `difficulty` and `clear`
    /// are set.
    pub fn from_args(difficulty: Option<Difficulty>, clear: bool) -> Result<Self> {
        match (difficulty, clear) {
            (Some(_), true) => Err(Error::ConflictingUpdate {
                field: "difficulty".to_string(),
            }),
            (Some(d), false) => Ok(DifficultyUpdate::Set(d)),
            (None, true) => Ok(DifficultyUpdate::Clear),
            (None, false) => Ok(DifficultyUpdate::Keep),
        }
    }

    /// Applies this update to a phase's optional `difficulty` in place.
    ///
    /// Public so the roadmaps extension (`rdm_ext_roadmaps::ops`) applies it
    /// to the roadmaps and phases it writes.
    pub fn apply(self, difficulty: &mut Option<Difficulty>) {
        match self {
            DifficultyUpdate::Keep => {}
            DifficultyUpdate::Set(d) => *difficulty = Some(d),
            DifficultyUpdate::Clear => *difficulty = None,
        }
    }
}

/// How an update should treat a phase's optional model tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModelTierUpdate {
    /// Leave the existing model tier unchanged.
    #[default]
    Keep,
    /// Set the model tier to this value.
    Set(ModelTier),
    /// Clear the model tier (set it to none).
    Clear,
}

impl ModelTierUpdate {
    /// Builds a [`ModelTierUpdate`] from a frontend's `model` value and
    /// `clear` flag.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConflictingUpdate`] if both `model` and `clear` are
    /// set.
    pub fn from_args(model: Option<ModelTier>, clear: bool) -> Result<Self> {
        match (model, clear) {
            (Some(_), true) => Err(Error::ConflictingUpdate {
                field: "model".to_string(),
            }),
            (Some(m), false) => Ok(ModelTierUpdate::Set(m)),
            (None, true) => Ok(ModelTierUpdate::Clear),
            (None, false) => Ok(ModelTierUpdate::Keep),
        }
    }

    /// Applies this update to a phase's optional `model` in place.
    ///
    /// Public so the roadmaps extension (`rdm_ext_roadmaps::ops`) applies it
    /// to the roadmaps and phases it writes.
    pub fn apply(self, model: &mut Option<ModelTier>) {
        match self {
            ModelTierUpdate::Keep => {}
            ModelTierUpdate::Set(m) => *model = Some(m),
            ModelTierUpdate::Clear => *model = None,
        }
    }
}

/// How an update should treat a phase's optional blocked reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReasonUpdate {
    /// Leave the existing reason unchanged.
    Keep,
    /// Set the blocked reason to this value.
    Set(String),
    /// Clear the blocked reason (set it to none).
    Clear,
}

impl ReasonUpdate {
    /// Builds a [`ReasonUpdate`] from a frontend's `reason` value and `clear`
    /// flag.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ConflictingUpdate`] if both `reason` and `clear` are
    /// set.
    pub fn from_args(reason: Option<String>, clear: bool) -> Result<Self> {
        match (reason, clear) {
            (Some(_), true) => Err(Error::ConflictingUpdate {
                field: "reason".to_string(),
            }),
            (Some(r), false) => Ok(ReasonUpdate::Set(r)),
            (None, true) => Ok(ReasonUpdate::Clear),
            (None, false) => Ok(ReasonUpdate::Keep),
        }
    }

    /// Applies this update to a phase's optional `blocked_reason` (or a
    /// task's `close_reason`) in place.
    ///
    /// Public so the tasks extension (`rdm_ext_tasks::ops`) applies a task's
    /// close reason exactly as the roadmaps extension's phase write applies a blocked reason.
    pub fn apply(self, reason: &mut Option<String>) {
        match self {
            ReasonUpdate::Keep => {}
            ReasonUpdate::Set(r) => *reason = Some(r),
            ReasonUpdate::Clear => *reason = None,
        }
    }
}

/// How an update should treat a phase's or task's recorded gate override.
///
/// Unlike its siblings this is not a user-facing keep/set/clear protocol — no
/// flag maps onto it directly. It is how the `reviewed` transition gate
/// communicates its decision down into the single write that applies the
/// status change, so the override is stamped (or dropped) *in lockstep* with
/// the status rather than in a second write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateOverrideUpdate {
    /// Leave the recorded override exactly as it is.
    Keep,
    /// Record this override — an operator bypassed the gate's record checks
    /// on this very transition.
    Set(GateOverride),
    /// Drop any recorded override unconditionally.
    ///
    /// What a *satisfied* gate passes: the write is authorized by real plan
    /// and change-review records now, so a previously recorded bypass is no
    /// longer operative and must not keep claiming otherwise in `phase show`.
    Clear,
    /// Drop the override on any status change **away from** `reviewed`, and
    /// preserve it otherwise.
    ///
    /// This is what the ungated primitives pass, so the restamp and merge
    /// paths clear it too: an override authorizes exactly the
    /// `reviewed` write it was made for, and can never be reused to authorize
    /// a later one.
    ClearOnLeavingReviewed,
}

impl GateOverrideUpdate {
    /// Applies this update to an item's `gate_override` in place, given
    /// whether the status write being applied lands on `reviewed`.
    ///
    /// `status_changed` is `false` for a `status: None` update, which
    /// preserves the existing override just as it preserves every other
    /// status-coupled field.
    ///
    /// Public so the tasks extension (`rdm_ext_tasks::ops`) stamps a task's
    /// override in the same lockstep the roadmaps extension's phase write does.
    pub fn apply(
        self,
        slot: &mut Option<GateOverride>,
        status_changed: bool,
        lands_on_reviewed: bool,
    ) {
        match self {
            GateOverrideUpdate::Keep => {}
            GateOverrideUpdate::Set(o) => *slot = Some(o),
            GateOverrideUpdate::Clear => *slot = None,
            GateOverrideUpdate::ClearOnLeavingReviewed => {
                if status_changed && !lands_on_reviewed {
                    *slot = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_from_args_maps_each_combination() {
        assert_eq!(
            BodyUpdate::from_args(None, false).unwrap(),
            BodyUpdate::Keep
        );
        assert_eq!(
            BodyUpdate::from_args(Some("hi".to_string()), false).unwrap(),
            BodyUpdate::Set("hi".to_string())
        );
        assert_eq!(
            BodyUpdate::from_args(None, true).unwrap(),
            BodyUpdate::Clear
        );
    }

    fn strs(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    fn applied(update: TagsUpdate, current: Option<&[&str]>) -> Option<Vec<String>> {
        let mut tags = current.map(strs);
        update.apply(&mut tags);
        tags
    }

    fn edit(add: &[&str], remove: &[&str]) -> TagsUpdate {
        TagsUpdate::Edit {
            add: strs(add),
            remove: strs(remove),
        }
    }

    #[test]
    fn tags_edit_add_keeps_others() {
        assert_eq!(
            applied(edit(&["a"], &[]), Some(&["b", "c"])),
            Some(strs(&["b", "c", "a"]))
        );
    }

    #[test]
    fn tags_edit_remove_keeps_others_including_reserved() {
        assert_eq!(
            applied(edit(&["a"], &["b"]), Some(&["b", "c", "depends-unlanded"])),
            Some(strs(&["c", "depends-unlanded", "a"]))
        );
    }

    #[test]
    fn tags_edit_removing_last_tag_yields_none() {
        assert_eq!(applied(edit(&[], &["only"]), Some(&["only"])), None);
    }

    #[test]
    fn tags_edit_add_existing_is_idempotent() {
        assert_eq!(
            applied(edit(&["b"], &[]), Some(&["a", "b"])),
            Some(strs(&["a", "b"]))
        );
    }

    #[test]
    fn tags_edit_remove_absent_is_noop() {
        assert_eq!(
            applied(edit(&[], &["zzz"]), Some(&["a"])),
            Some(strs(&["a"]))
        );
        assert_eq!(applied(edit(&[], &["zzz"]), None), None);
    }

    #[test]
    fn tags_edit_normalizes_add_and_remove() {
        assert_eq!(
            applied(edit(&[" x ", "", "x"], &[" a "]), Some(&["a", "b"])),
            Some(strs(&["b", "x"]))
        );
    }

    #[test]
    fn tags_set_normalizes() {
        assert_eq!(
            applied(TagsUpdate::Set(strs(&["a", " ", "b", "a"])), Some(&["z"])),
            Some(strs(&["a", "b"]))
        );
        assert_eq!(applied(TagsUpdate::Set(strs(&[" "])), Some(&["z"])), None);
    }

    #[test]
    fn tags_from_parts_maps_each_combination() {
        assert_eq!(
            TagsUpdate::from_parts(None, vec![], vec![]).unwrap(),
            TagsUpdate::Keep
        );
        assert_eq!(
            TagsUpdate::from_parts(Some(strs(&["a"])), vec![], vec![]).unwrap(),
            TagsUpdate::Set(strs(&["a"]))
        );
        assert_eq!(
            TagsUpdate::from_parts(None, strs(&["a"]), strs(&["b"])).unwrap(),
            edit(&["a"], &["b"])
        );
        let err = TagsUpdate::from_parts(Some(strs(&["a"])), vec![], strs(&["b"])).unwrap_err();
        assert!(matches!(err, Error::ConflictingUpdate { field } if field == "tags"));
    }

    #[test]
    fn from_args_rejects_value_and_clear_together() {
        let err = BodyUpdate::from_args(Some(String::new()), true).unwrap_err();
        assert_eq!(err.to_string(), "cannot set both 'body' and 'clear_body'");
        assert!(matches!(err, Error::ConflictingUpdate { field } if field == "body"));

        let err = TagsUpdate::from_args(Some(vec![]), true).unwrap_err();
        assert!(matches!(err, Error::ConflictingUpdate { field } if field == "tags"));

        let err = PriorityUpdate::from_args(Some(Priority::High), true).unwrap_err();
        assert_eq!(
            err.to_string(),
            "cannot set both 'priority' and 'clear_priority'"
        );
        assert!(matches!(err, Error::ConflictingUpdate { field } if field == "priority"));

        let err = DifficultyUpdate::from_args(Some(Difficulty::Hard), true).unwrap_err();
        assert_eq!(
            err.to_string(),
            "cannot set both 'difficulty' and 'clear_difficulty'"
        );
        assert!(matches!(err, Error::ConflictingUpdate { field } if field == "difficulty"));

        let err = ModelTierUpdate::from_args(Some(ModelTier::Large), true).unwrap_err();
        assert_eq!(err.to_string(), "cannot set both 'model' and 'clear_model'");
        assert!(matches!(err, Error::ConflictingUpdate { field } if field == "model"));

        let err = ReasonUpdate::from_args(Some("blocked on X".to_string()), true).unwrap_err();
        assert_eq!(
            err.to_string(),
            "cannot set both 'reason' and 'clear_reason'"
        );
        assert!(matches!(err, Error::ConflictingUpdate { field } if field == "reason"));
    }

    #[test]
    fn title_from_args_maps_each_combination() {
        assert_eq!(TitleUpdate::from_args(None), TitleUpdate::Keep);
        assert_eq!(
            TitleUpdate::from_args(Some("New Title".to_string())),
            TitleUpdate::Set("New Title".to_string())
        );
    }

    #[test]
    fn title_apply_keep_leaves_existing_untouched() {
        let mut t = "Original".to_string();
        TitleUpdate::Keep.apply(&mut t).unwrap();
        assert_eq!(t, "Original");
    }

    #[test]
    fn title_apply_set_overwrites_existing_verbatim() {
        let mut t = "Original".to_string();
        // Surrounding whitespace is preserved verbatim (only the emptiness check trims).
        TitleUpdate::Set("  Renamed  ".to_string())
            .apply(&mut t)
            .unwrap();
        assert_eq!(t, "  Renamed  ");
    }

    #[test]
    fn title_apply_rejects_empty_string() {
        let mut t = "Original".to_string();
        let err = TitleUpdate::Set(String::new()).apply(&mut t).unwrap_err();
        assert!(matches!(err, Error::EmptyTitle));
        // Hard reject: the existing title is left untouched.
        assert_eq!(t, "Original");
    }

    #[test]
    fn title_apply_rejects_whitespace_only() {
        let mut t = "Original".to_string();
        let err = TitleUpdate::Set("   \t\n".to_string())
            .apply(&mut t)
            .unwrap_err();
        assert!(matches!(err, Error::EmptyTitle));
        assert_eq!(
            err.to_string(),
            "title cannot be empty or whitespace-only — pass a non-empty `title` (omit `title` to leave the existing title unchanged)"
        );
        assert_eq!(t, "Original");
    }

    #[test]
    fn reason_from_args_maps_each_combination() {
        assert_eq!(
            ReasonUpdate::from_args(None, false).unwrap(),
            ReasonUpdate::Keep
        );
        assert_eq!(
            ReasonUpdate::from_args(Some("ambiguous AC".to_string()), false).unwrap(),
            ReasonUpdate::Set("ambiguous AC".to_string())
        );
        assert_eq!(
            ReasonUpdate::from_args(None, true).unwrap(),
            ReasonUpdate::Clear
        );
    }

    #[test]
    fn reason_apply_arms() {
        // Keep: leaves both Some and None untouched.
        let mut r = Some("blocked on X".to_string());
        ReasonUpdate::Keep.apply(&mut r);
        assert_eq!(r, Some("blocked on X".to_string()));
        let mut r = None;
        ReasonUpdate::Keep.apply(&mut r);
        assert_eq!(r, None);

        // Set: overwrites None and an existing value.
        let mut r = None;
        ReasonUpdate::Set("first".to_string()).apply(&mut r);
        assert_eq!(r, Some("first".to_string()));
        ReasonUpdate::Set("second".to_string()).apply(&mut r);
        assert_eq!(r, Some("second".to_string()));

        // Clear: drops an existing value.
        ReasonUpdate::Clear.apply(&mut r);
        assert_eq!(r, None);
    }

    #[test]
    fn difficulty_apply_arms() {
        // Keep: leaves both Some and None untouched.
        let mut d = Some(Difficulty::Hard);
        DifficultyUpdate::Keep.apply(&mut d);
        assert_eq!(d, Some(Difficulty::Hard));
        let mut d = None;
        DifficultyUpdate::Keep.apply(&mut d);
        assert_eq!(d, None);

        // Set: overwrites None and an existing value.
        let mut d = None;
        DifficultyUpdate::Set(Difficulty::Easy).apply(&mut d);
        assert_eq!(d, Some(Difficulty::Easy));
        DifficultyUpdate::Set(Difficulty::Moderate).apply(&mut d);
        assert_eq!(d, Some(Difficulty::Moderate));

        // Clear: drops an existing value.
        DifficultyUpdate::Clear.apply(&mut d);
        assert_eq!(d, None);
    }

    #[test]
    fn model_tier_apply_arms() {
        let mut m = Some(ModelTier::Large);
        ModelTierUpdate::Keep.apply(&mut m);
        assert_eq!(m, Some(ModelTier::Large));

        let mut m = None;
        ModelTierUpdate::Set(ModelTier::Small).apply(&mut m);
        assert_eq!(m, Some(ModelTier::Small));
        ModelTierUpdate::Set(ModelTier::Medium).apply(&mut m);
        assert_eq!(m, Some(ModelTier::Medium));

        ModelTierUpdate::Clear.apply(&mut m);
        assert_eq!(m, None);
    }

    fn an_override() -> GateOverride {
        GateOverride {
            reason: "operator: hotfix".to_string(),
            actor: "alice".to_string(),
            at: chrono::NaiveDate::from_ymd_opt(2026, 9, 13).unwrap(),
        }
    }

    #[test]
    fn gate_override_keep_never_touches_the_slot() {
        let mut slot = Some(an_override());
        GateOverrideUpdate::Keep.apply(&mut slot, true, false);
        assert!(slot.is_some());
        let mut slot = None;
        GateOverrideUpdate::Keep.apply(&mut slot, true, true);
        assert!(slot.is_none());
    }

    #[test]
    fn gate_override_clear_drops_it_unconditionally() {
        let mut slot = Some(an_override());
        GateOverrideUpdate::Clear.apply(&mut slot, true, true);
        assert!(slot.is_none());
    }

    #[test]
    fn gate_override_set_stamps_the_override() {
        let mut slot = None;
        GateOverrideUpdate::Set(an_override()).apply(&mut slot, true, true);
        assert_eq!(slot.as_ref().unwrap().actor, "alice");
    }

    #[test]
    fn clear_on_leaving_reviewed_drops_only_on_a_move_away_from_reviewed() {
        // A status change away from `reviewed` drops it.
        let mut slot = Some(an_override());
        GateOverrideUpdate::ClearOnLeavingReviewed.apply(&mut slot, true, false);
        assert!(slot.is_none(), "a stale override must never survive");

        // A status change that lands ON `reviewed` preserves it (the gated
        // entry will have replaced it with `Set` when it is a fresh bypass).
        let mut slot = Some(an_override());
        GateOverrideUpdate::ClearOnLeavingReviewed.apply(&mut slot, true, true);
        assert!(slot.is_some());

        // `status: None` preserves it, like every other status-coupled field.
        let mut slot = Some(an_override());
        GateOverrideUpdate::ClearOnLeavingReviewed.apply(&mut slot, false, false);
        assert!(slot.is_some());
    }
}
