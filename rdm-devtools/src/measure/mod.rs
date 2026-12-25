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
//! | `mine-refuter-corpus` | the refuter-corpus miner script | [`refuter_agreement::miner`] |
//! | `refuter-agreement` | the refuter-agreement runner script and its library | [`refuter_agreement`] |
//! | `archive-transcripts` | — (new) | [`archive`] |
//! | `refuter-agreement` | `scripts/run-refuter-agreement.mjs` + `scripts/lib/refuter-agreement.mjs` | [`refuter_agreement`] |
//! | `label-refuter-corpus` | — (new) | [`refuter_agreement::labels`], [`refuter_agreement::checkout`] |
//! | `index-dispatch` | — (new) | [`estimate_history::dispatch_index`] |
//! | `mine-estimate-corpus` | — (new) | [`estimate_history::miner`] |
//! | `estimate-eval select` / `prompts` / `rate` / `score` | — (new) | [`estimate_history`] |
//! | `scbench run` | — (new) | [`scbench`] |
//! | `scbench report` | — (new) | [`scbench::report`] |
//! | `scbench ladder` | — (new) | [`scbench::ladder`] |
//! | `scbench image build` / `check` | — (new) | [`scbench::image`] |
//! | `task-page` | — (new) | [`task_page`] |
//! | `history-index` | — (new) | [`history_index`] |
//!
//! Measurement orchestration, parsing, scoring and reporting are Rust. The
//! refuter tools replay the one-finding refuter call their corpora were
//! recorded with, which only [`refuter_agreement::recorded`] still has.
//! `estimate-eval prompts` calls the live estimator module, and is the one
//! path that needs Node.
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
pub mod lane_workflow;
pub mod refuter_agreement;
pub mod scbench;
pub mod sidecar;
pub mod task_page;

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Default overall deadline of a measurement's Node host (a real corpus makes
/// a few thousand calls).
pub const DEFAULT_HOST_TIMEOUT: Duration = Duration::from_secs(600);

/// The repository checkout this crate was built from.
pub fn checkout_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}
