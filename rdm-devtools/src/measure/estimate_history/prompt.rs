//! The candidate estimator prompt, built by the estimator module's own
//! `buildEstimatorPrompt`, never copied.
//!
//! [`NodeEstimatorPrompt`] imports an estimator module (by default the
//! canonical `.claude/workflows/lib/estimate.mjs`) through the workflow
//! binding. A candidate prompt is a copy of that file with an edited
//! `buildEstimatorPrompt`, passed with `--estimator-lib`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::corpus::CorpusItem;
use crate::measure::checkout_root;
use crate::measure::refuter_agreement::corpus::sha256;
use crate::workflow::{Host, HostConfig};

/// The canonical estimator source: `<checkout>/.claude/workflows/lib/estimate.mjs`.
#[must_use]
pub fn default_estimator_lib() -> PathBuf {
    checkout_root().join(".claude/workflows/lib/estimate.mjs")
}

/// Builds the estimator prompt for one body.
pub trait EstimatorPrompt {
    /// `buildEstimatorPrompt(body)`.
    ///
    /// # Errors
    ///
    /// When the estimator module throws or cannot be reached.
    fn build(&mut self, body: &str) -> Result<String, String>;
}

/// [`EstimatorPrompt`] over a real estimator module, executed by Node.
pub struct NodeEstimatorPrompt {
    host: Host,
    function: Value,
    lib: PathBuf,
}

impl std::fmt::Debug for NodeEstimatorPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeEstimatorPrompt")
            .field("lib", &self.lib)
            .finish_non_exhaustive()
    }
}

impl NodeEstimatorPrompt {
    /// Starts a host and imports `lib`'s `buildEstimatorPrompt`.
    ///
    /// # Errors
    ///
    /// When `lib` does not exist, Node cannot be started, or the module does
    /// not export `buildEstimatorPrompt`.
    pub fn start(lib: &Path, timeout: Duration) -> Result<Self, String> {
        if !lib.is_file() {
            return Err(format!(
                "the estimator source {} does not exist; pass --estimator-lib <path to estimate.mjs>",
                lib.display()
            ));
        }
        let mut host = Host::start(&HostConfig::new().timeout(timeout))
            .map_err(|e| format!("could not start the estimator host: {e}"))?;
        let module = host
            .import(lib)
            .map_err(|e| format!("importing {} failed: {e}", lib.display()))?;
        let function = host
            .export(&module, "buildEstimatorPrompt")
            .map_err(|e| format!("{} has no buildEstimatorPrompt: {e}", lib.display()))?;
        Ok(Self {
            host,
            function,
            lib: lib.to_owned(),
        })
    }

    /// Ends the host.
    ///
    /// # Errors
    ///
    /// When the runtime did not exit cleanly.
    pub fn shutdown(self) -> Result<(), String> {
        self.host
            .shutdown()
            .map_err(|e| format!("the estimator host did not shut down cleanly: {e}"))
    }
}

impl EstimatorPrompt for NodeEstimatorPrompt {
    fn build(&mut self, body: &str) -> Result<String, String> {
        let v = self
            .host
            .call(&self.function, vec![Value::String(body.to_owned())])
            .map_err(|e| format!("buildEstimatorPrompt in {} failed: {e}", self.lib.display()))?;
        v.as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("buildEstimatorPrompt returned a non-string: {v}"))
    }
}

/// One prompt to rate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptRecord {
    /// The corpus item's project.
    pub project: String,
    /// The corpus item id.
    pub id: String,
    /// The full prompt.
    pub prompt: String,
    /// sha256 of [`prompt`](Self::prompt).
    pub prompt_sha256: String,
    /// sha256 of the estimator module the prompt was built with.
    pub estimator_lib_sha256: String,
}

/// Which corpus split to emit prompts for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    /// The development split.
    Dev,
    /// The held-out split.
    Heldout,
    /// Every item.
    All,
}

impl Split {
    fn keeps(self, item: &CorpusItem) -> bool {
        match self {
            Self::Dev => item.split == "dev",
            Self::Heldout => item.split == "heldout",
            Self::All => true,
        }
    }
}

/// Builds one prompt per item of `split`, in corpus order.
///
/// # Errors
///
/// When the estimator fails on any body.
pub fn build_prompts(
    corpus: &[CorpusItem],
    split: Split,
    estimator: &mut dyn EstimatorPrompt,
    estimator_lib_sha256: &str,
) -> Result<Vec<PromptRecord>, String> {
    corpus
        .iter()
        .filter(|i| split.keeps(i))
        .map(|item| {
            let prompt = estimator.build(&item.pre_dispatch_body)?;
            Ok(PromptRecord {
                project: item.project.clone(),
                id: item.id.clone(),
                prompt_sha256: sha256(&prompt),
                prompt,
                estimator_lib_sha256: estimator_lib_sha256.to_owned(),
            })
        })
        .collect()
}

/// Reads a prompts JSONL file.
///
/// # Errors
///
/// When the file cannot be read or a line is not a prompt record.
pub fn load_prompts(path: &Path) -> Result<Vec<PromptRecord>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read prompts {}: {e}", path.display()))?;
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            serde_json::from_str(l)
                .map_err(|e| format!("prompts line {} is not a prompt record: {e}", i + 1))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::estimate_history::corpus::{Outcome, tests::item};

    struct Echo;
    impl EstimatorPrompt for Echo {
        fn build(&mut self, body: &str) -> Result<String, String> {
            Ok(format!("rate: {body}"))
        }
    }

    #[test]
    fn prompts_follow_the_split_and_hash_the_prompt() {
        let corpus: Vec<_> = (0..40)
            .map(|i| item(&format!("task/t{i}"), "tier", Outcome::default()))
            .collect();
        let all = build_prompts(&corpus, Split::All, &mut Echo, "lib").unwrap();
        assert_eq!(all.len(), 40);
        assert_eq!(all[0].project, "p");
        assert_eq!(all[0].prompt, "rate: do the thing");
        assert_eq!(all[0].prompt_sha256, sha256("rate: do the thing"));
        let held = build_prompts(&corpus, Split::Heldout, &mut Echo, "lib").unwrap();
        let dev = build_prompts(&corpus, Split::Dev, &mut Echo, "lib").unwrap();
        assert_eq!(held.len() + dev.len(), 40);
        assert!(
            held.iter()
                .all(|p| corpus.iter().any(|c| c.id == p.id && c.split == "heldout"))
        );
    }
}
