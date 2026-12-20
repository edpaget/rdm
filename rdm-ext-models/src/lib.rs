#![warn(missing_docs)]
//! rdm-ext-models: rdm's built-in `models` extension, and the model-tier
//! sizing policy it serves.
//!
//! The crate owns model policy: turning a dispatch step into a model and a
//! reasoning effort on a host ([`policy`]), the `[models]` configuration
//! table it reads and validates ([`config`]), the JSON `rdm model resolve`
//! and `rdm model show` print with `--format json` ([`json`]) and their
//! views ([`display`]), and the policy's refusals ([`Error`]).
//!
//! [`ModelsExtension`] offers the policy as host operations:
//! `model.resolve` and `model.show`, from which `rdm model resolve` and
//! `rdm model show` are generated,
//! `model.agents`, the model-specific agents the policy dispatches through
//! (what `rdm agent-config` renders), and `model.step`, which checks a
//! dispatch step name for an extension that records one. Other extensions
//! reach model policy only through these operations. Each loads `[models]`
//! with [`config::load_strict`], as `rdm model` does: the repo `rdm.toml`
//! read through the host's store, the global config through
//! [`rdm_core::root::read_global_config_text`].
//!
//! rdm-core keeps a config file's `[models]` table only as an opaque value,
//! so that rewriting the file keeps it; this crate is its one reader.
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-models` cargo feature.

pub mod config;
pub mod display;
mod error;
mod extension;
pub mod json;
pub mod policy;

pub use error::{Error, Result};
pub use extension::ModelsExtension;
