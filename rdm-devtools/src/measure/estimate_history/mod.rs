//! `rdm-measure mine-estimate-corpus` and `rdm-measure estimate-eval`: an
//! offline outcome evaluation of the difficulty estimator.
//!
//! The question: do a candidate estimator prompt's blind ratings of
//! historical phases and tasks predict how hard they actually turned out?
//!
//! - [`miner`] reads the plan repo **only through rdm-core** (its revision
//!   history, plans, reviews and run records) and writes a corpus of
//!   finished items: the body as it was when work began, the difficulty
//!   recorded at dispatch, and the outcome that followed ([`corpus`],
//!   [`outcome`]).
//! - `rdm-measure index-dispatch` joins the run records to archived
//!   transcripts, one record per dispatch unit with its tokens by role
//!   ([`dispatch_index`]).
//! - `estimate-eval select` sorts the corpora's projects into those a prompt is
//!   tuned on and those held out ([`study`]), by the rework each [`target`]
//!   counts.
//! - `estimate-eval prompts` builds each item's prompt with the estimator
//!   module's own `buildEstimatorPrompt` ([`prompt`]); it spends nothing.
//! - `estimate-eval rate` pipes each prompt into a rater command the caller
//!   names, blind to the plan repo ([`rate`]). COST: this is the only step
//!   that can spend, and only with an explicit `--rater-cmd`.
//! - `estimate-eval score` is pure: per-era Spearman correlation of the
//!   ratings with the burden of rework and escalation, and the misrated
//!   tails ([`score`], [`report`]). [`stats`] has the statistics for scoring
//!   each target apart, with intervals.
//!
//! See `docs/estimator-history-eval.md` for the definitions, the stated
//! gaps and the baseline of the current prompt.

pub mod corpus;
pub mod dispatch_index;
pub mod miner;
pub mod outcome;
pub mod prompt;
pub mod rate;
pub mod report;
pub mod score;
pub mod stats;
pub mod study;
pub mod target;
