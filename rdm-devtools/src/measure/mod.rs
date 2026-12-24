//! Repository-only measurement tools behind the `rdm-measure` binary.
//!
//! Most replace the JavaScript instruments that measured the autonomous
//! lane's token spend and graded refuter behaviour; `scbench run`,
//! `scbench report`, `scbench ladder`, `scbench image`, `task-page` and
//! `history-index` (which time rdm itself, not the lane) are new:
//!
//! | Subcommand | Replaces | Module |
//! |---|---|---|
//! | `lane-tokens` | the lane-token script and its token-report library | [`lane_tokens`], [`sidecar`] |
//! | `refuter-severity` | the refuter-severity script | [`refuter_severity`] |
//! | `mine-refuter-corpus` | the refuter-corpus miner script | [`refuter_agreement::miner`] |
//! | `refuter-agreement` | the refuter-agreement runner script and its library | [`refuter_agreement`] |
//! | `archive-transcripts` | — (new) | [`archive`] |
//! | `refuter-agreement` | `scripts/run-refuter-agreement.mjs` + `scripts/lib/refuter-agreement.mjs` | [`refuter_agreement`] |
//! | `label-refuter-corpus` | — (new) | [`refuter_agreement::labels`], [`refuter_agreement::checkout`] |
//! | `mine-estimate-corpus` | — (new) | [`estimate_history::miner`] |
//! | `estimate-eval prompts` / `rate` / `score` | — (new) | [`estimate_history`] |
//! | `scbench run` | — (new) | [`scbench`] |
//! | `scbench report` | — (new) | [`scbench::report`] |
//! | `scbench ladder` | — (new) | [`scbench::ladder`] |
//! | `scbench image build` / `check` | — (new) | [`scbench::image`] |
//! | `task-page` | — (new) | [`task_page`] |
//! | `history-index` | — (new) | [`history_index`] |
//!
//! Measurement orchestration, parsing, scoring and reporting are Rust. The
//! few canonical workflow decisions a measurement replays (ranking, gating,
//! the refuter prompt, the dimension table, the non-gating severity set) are
//! called in the real `.claude/workflows/lib/review.mjs` through
//! [`review_rules`], never copied; only those paths need Node.
//!
//! [`jsnum`], [`jsjson`] and [`jsdate`] reproduce the JavaScript number
//! formatting, JSON key order and `Date.parse` the committed figures were
//! produced with, so the golden outputs captured from the JS tools are the
//! regression evidence.

pub mod archive;
pub mod args;
pub mod estimate_history;
pub mod history_index;
pub mod jsdate;
pub mod jsjson;
pub mod jsnum;
pub mod lane_tokens;
pub mod refuter_agreement;
pub mod refuter_severity;
pub mod review_rules;
pub mod scbench;
pub mod sidecar;
pub mod task_page;
