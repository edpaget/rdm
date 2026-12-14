//! The worktree **observation** vocabulary.
//!
//! The `reviewed` transition gate (the `gates` extension, `rdm-ext-gates`)
//! has to know one thing about the *source* repository — "is the worktree
//! this item is being implemented in clean?" — and the worktrees extension
//! (`rdm-ext-worktrees`) is what looks. The two extensions may not depend
//! on each other, so the answer travels between them as data in the types
//! here: [`WorktreeCheck`], what was seen in one worktree, and
//! [`WorktreeObservation`], one probe answer (no worktree, a check, or the
//! probe's failure as text), the form the gate receives it in through the
//! `gate.check` operation's `observed` input.
//!
//! The probe itself, its fail-closed `git status --porcelain` parser, the
//! worktree-selection policy and the review-source pin are the worktrees
//! extension's: `rdm_ext_worktrees::probe` and `rdm_ext_worktrees::source`.

/// What a worktree probe reports about one item's worktree.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorktreeCheck {
    /// Absolute path of the worktree, as the refusal should name it.
    pub path: String,
    /// Observed full source HEAD, when available.
    pub head: Option<String>,
    /// Observed source branch, when available.
    pub branch: Option<String>,
    /// Uncommitted paths, already capped by the probe that produced the
    /// check. Empty **and** `observable` means clean.
    pub dirty: Vec<String>,
    /// How many further dirty paths were dropped by the cap.
    pub truncated: usize,
    /// Whether the status output could be read at all.
    ///
    /// `false` is the fail-closed branch: `git status` produced text that
    /// yielded no parsable path, so rdm cannot tell whether the worktree is
    /// clean. The gate reports that as *unobservable*, never as clean.
    pub observable: bool,
}

impl WorktreeCheck {
    /// Whether the worktree was observed to have no uncommitted changes.
    ///
    /// An *unobservable* worktree is never clean.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.observable && self.dirty.is_empty()
    }
}

/// A worktree probe's one answer about one item, kept as data.
///
/// The `reviewed` gate observes an item's worktree once per write. A writer
/// whose probe is bound to an explicit source checkout takes that answer
/// before the write and hands it to the gate as this value, so the gate
/// never needs the probe itself — and a gate reached through the extension
/// host receives it as JSON, tagged by `kind`:
/// `{"kind": "none"}`, `{"kind": "check", …}` or
/// `{"kind": "error", "message": …}`.
///
/// ```
/// use rdm_core::worktree::{WorktreeCheck, WorktreeObservation};
///
/// let seen = WorktreeObservation::Check(WorktreeCheck {
///     path: "/wt/fix".to_string(),
///     head: None,
///     branch: None,
///     dirty: Vec::new(),
///     truncated: 0,
///     observable: true,
/// });
/// assert!(seen.clone().into_result().unwrap().unwrap().is_clean());
///
/// let json = serde_json::to_value(&seen).unwrap();
/// assert_eq!(json["kind"], "check");
/// let back: WorktreeObservation = serde_json::from_value(json).unwrap();
/// assert_eq!(back, seen);
///
/// let failed = WorktreeObservation::Error { message: "no git".to_string() };
/// assert_eq!(failed.into_result(), Err("no git".to_string()));
/// assert_eq!(WorktreeObservation::None.into_result(), Ok(None));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum WorktreeObservation {
    /// rdm manages no worktree for the item: the probe's benign miss.
    None,
    /// The worktree the probe found, and what it saw there.
    Check(WorktreeCheck),
    /// The probe failed; the error's text.
    Error {
        /// What went wrong, as the probe's error displays.
        message: String,
    },
}

impl WorktreeObservation {
    /// The answer in the shape a probe's `worktree_for` gives it, with an
    /// error as its text.
    ///
    /// # Errors
    ///
    /// The probe error's text, for [`WorktreeObservation::Error`].
    pub fn into_result(self) -> std::result::Result<Option<WorktreeCheck>, String> {
        match self {
            Self::None => Ok(None),
            Self::Check(check) => Ok(Some(check)),
            Self::Error { message } => Err(message),
        }
    }
}
