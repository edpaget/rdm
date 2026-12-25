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
//! - `estimate-eval prompts` builds the prompts of one split with the estimator
//!   module's own functions ([`prompt`]); it spends nothing.
//! - `estimate-eval rate` pipes each prompt several times into a rater command
//!   the caller names, blind to the plan repo, and resumes a run that was cut
//!   short ([`rate`]). COST: this is the only step that can spend, and only
//!   with an explicit `--rater-cmd`.
//! - `estimate-eval score` is pure: how well the ratings of the dev split tell
//!   reworked items from clean ones, each target apart, with intervals and the
//!   paired difference to a baseline ([`score`], [`stats`], [`report`]), and
//!   the misrated items for a local file.
//! - `estimate-eval score --holdout` does so on the held-out set, once for each
//!   registered candidate: it enters the result in a committed ledger and
//!   decides by a fixed rule whether the candidate is adopted ([`holdout`]).
//! - [`fit`] fits a small monotonic [`formula`] that turns a scorer model's
//!   scores of an item into its difficulty. [`scorer`] says what the model is
//!   asked, [`local_scorer`] asks one on this machine, and [`forms`] chooses
//!   the form of the request: [`generate`] or [`decide`].
//!   [`scores`] keeps the answers, and [`memory`] measures the server.
//!   `rdm-measure fit-estimator` does all of it for the history of plan repos
//!   ([`refit`]).
//! - `estimate-eval scores` gives the items of one split their [`scores`], and
//!   `estimate-eval apply-formula` turns those into ratings by a fitted formula
//!   ([`mod@apply`]), which `estimate-eval score` reads like any others. COST:
//!   `scores` spends with `--scorer-cmd`.
//!
//! See `docs/estimator-history-eval.md` for the definitions, the stated
//! gaps and the baseline of the current prompt.

pub mod apply;
pub mod corpus;
pub mod decide;
pub mod dispatch_index;
pub mod fit;
pub mod forms;
pub mod formula;
pub mod generate;
pub mod holdout;
pub mod local_scorer;
pub mod memory;
pub mod miner;
pub mod outcome;
pub mod prompt;
pub mod rate;
pub mod refit;
pub mod report;
pub mod score;
pub mod scorer;
pub mod scores;
pub mod stats;
pub mod study;
pub mod target;
