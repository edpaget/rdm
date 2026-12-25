//! The models a run pins and their list prices, read from the manifest's
//! model files once, before anything is spawned.
//!
//! A model file is the only place of a model's id and price: the manifest
//! names files, never an id. What is read here goes into the run record, so
//! the run is reported at the prices it started with whatever happens to the
//! files afterwards.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rdm_transcript::usage::TokenUsage;
use serde::{Deserialize, Serialize};

use super::manifest::{LaneAlias, Manifest};

/// A 1-hour cache write's price as a multiple of the input price (Anthropic's
/// 1-hour write rate); the model file's `cache_write` is the 5-minute rate.
pub const HOUR_CACHE_WRITE_INPUT_MULTIPLIER: f64 = 2.0;

/// One model file's names and list prices (USD per million tokens).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelPrice {
    /// The model's full id.
    pub internal_name: Option<String>,
    /// The other names it is priced under.
    pub aliases: Vec<String>,
    /// Uncached input.
    pub input: f64,
    /// Output.
    pub output: f64,
    /// Cache reads.
    pub cache_read: f64,
    /// 5-minute cache writes.
    pub cache_write: f64,
}

#[derive(Deserialize)]
struct ModelFileYaml {
    #[serde(default)]
    internal_name: Option<String>,
    #[serde(default)]
    aliases: Vec<String>,
    pricing: PricingYaml,
}

#[derive(Deserialize)]
struct PricingYaml {
    input: f64,
    output: f64,
    cache_read: f64,
    cache_write: f64,
}

impl ModelPrice {
    /// Parses an SCBench model file's `internal_name`, `aliases` and
    /// `pricing`.
    ///
    /// # Errors
    ///
    /// When it is not YAML of that shape.
    pub fn parse(text: &str) -> Result<Self, String> {
        let y: ModelFileYaml = serde_saphyr::from_str(text).map_err(|e| e.to_string())?;
        Ok(Self {
            internal_name: y.internal_name,
            aliases: y.aliases,
            input: y.pricing.input,
            output: y.pricing.output,
            cache_read: y.pricing.cache_read,
            cache_write: y.pricing.cache_write,
        })
    }

    /// Reads the model file at `path`; `None` when it does not exist.
    ///
    /// # Errors
    ///
    /// When it exists but cannot be read or parsed, naming it.
    pub fn read(path: &Path) -> Result<Option<Self>, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(format!(
                    "cannot read the model file {}: {e}",
                    path.display()
                ));
            }
        };
        Self::parse(&text)
            .map(Some)
            .map_err(|e| format!("cannot parse the model file {}: {e}", path.display()))
    }

    /// Whether `model` is the file's `internal_name` or one of its aliases.
    pub fn names(&self, model: &str) -> bool {
        self.internal_name
            .iter()
            .chain(&self.aliases)
            .any(|n| n == model)
    }

    /// `usage`'s dollars at these prices.
    #[allow(
        clippy::cast_precision_loss,
        reason = "token counts are far below 2^53"
    )]
    pub fn cost(&self, usage: &TokenUsage) -> f64 {
        (usage.input as f64 * self.input
            + usage.output as f64 * self.output
            + usage.cache_read as f64 * self.cache_read
            + usage.cache_write_5m as f64 * self.cache_write
            + usage.cache_write_1h as f64 * self.input * HOUR_CACHE_WRITE_INPUT_MULTIPLIER)
            / 1_000_000.0
    }
}

/// The pinned lane models and every pinned model's price.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RunModels {
    /// The full model id each lane alias stands for.
    pub lane: BTreeMap<LaneAlias, String>,
    /// One entry per model file, the session's first.
    pub prices: Vec<ModelPrice>,
}

impl RunModels {
    /// Reads the session's model file and every lane model file of
    /// `manifest`, a file named more than once only once.
    ///
    /// # Errors
    ///
    /// When a file is missing, cannot be read or does not parse, or a lane
    /// model file has no `internal_name` to pin its alias to; each names the
    /// file.
    pub fn read(manifest: &Manifest) -> Result<Self, String> {
        let mut files: Vec<(PathBuf, ModelPrice)> = Vec::new();
        price_at(&mut files, &manifest.model_file_source())?;
        let mut lane = BTreeMap::new();
        for (alias, path) in manifest.lane_model_sources() {
            let id = price_at(&mut files, &path)?.internal_name.ok_or_else(|| {
                format!(
                    "the model file {} has no internal_name, which agent.lane_models.{} needs",
                    path.display(),
                    alias.as_str()
                )
            })?;
            lane.insert(alias, id);
        }
        Ok(Self {
            lane,
            prices: files.into_iter().map(|(_, price)| price).collect(),
        })
    }
}

/// The price in the model file at `path`, added to `files` when it is not
/// there yet.
fn price_at(files: &mut Vec<(PathBuf, ModelPrice)>, path: &Path) -> Result<ModelPrice, String> {
    if let Some((_, price)) = files.iter().find(|(p, _)| p == path) {
        return Ok(price.clone());
    }
    let price = ModelPrice::read(path)?
        .ok_or_else(|| format!("the model file {} does not exist", path.display()))?;
    files.push((path.to_path_buf(), price.clone()));
    Ok(price)
}
