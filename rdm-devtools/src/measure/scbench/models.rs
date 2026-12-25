//! The models a run pins and their list prices, read from the manifest's
//! model files once, before anything is spawned.
//!
//! A model file is the only place of a model's id and price: the manifest
//! names files, never an id. What is read here goes into the run record, so
//! the run is reported at the prices it started with whatever happens to the
//! files afterwards.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::manifest::{LaneAlias, Manifest};
use super::stages::ModelPrice;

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
