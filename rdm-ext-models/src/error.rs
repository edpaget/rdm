//! The models extension's errors: the model-policy refusals, plus every
//! `rdm_core` error the policy passes on.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source, so an error chain reads exactly as
//! it did when model policy lived in `rdm-core`.

use std::fmt;

use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

use crate::policy::PresetSource;

/// Errors the model policy returns.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a config file that does not parse or validate.
    Core(rdm_core::error::Error),
    /// A model policy was requested for a preset name that is neither a
    /// built-in preset nor a configured `[models.presets.<name>]` table.
    UnknownModelPreset {
        /// The preset name that was requested.
        name: String,
        /// Where the name came from when it was picked by
        /// [`crate::policy::select_preset`]; `None` when the name was
        /// passed to [`crate::policy::ModelPolicy::for_preset`] directly.
        source: Option<PresetSource>,
        /// Every preset name that is available, sorted (see
        /// [`crate::policy::available_presets`]).
        available: Vec<String>,
    },
    /// A non-zero escalation count was given for a dispatch step that does
    /// not escalate (only `plan-revise` and `implement-rework` do; see
    /// [`crate::policy::ModelPolicy::resolve_request`]).
    StepDoesNotEscalate {
        /// The dispatch step that was given the escalation.
        step: String,
    },
    /// An item tier (the refuter clamp's input, `--item-tier`) was given for
    /// a dispatch step other than `review-verify` (see
    /// [`crate::policy::ModelPolicy::resolve_request`]).
    ItemTierNotApplicable {
        /// The dispatch step that was given the item tier.
        step: String,
    },
}

/// A `Result` whose error is the models extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::UnknownModelPreset {
                name,
                source,
                available,
            } => {
                write!(f, "unknown model preset '{name}'")?;
                if let Some(source) = source {
                    write!(f, " (from the {source})")?;
                }
                write!(f, " — available presets: {}", available.join(", "))
            }
            Error::StepDoesNotEscalate { step } => write!(
                f,
                "step '{step}' does not escalate — only plan-revise and implement-rework take an escalation count"
            ),
            Error::ItemTierNotApplicable { step } => {
                write!(f, "--item-tier applies only to review-verify, not '{step}'")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            // Transparent: the core error's own source, not the core error,
            // so a chain does not print its message twice.
            Error::Core(err) => std::error::Error::source(err),
            _ => None,
        }
    }
}

impl From<rdm_core::error::Error> for Error {
    fn from(err: rdm_core::error::Error) -> Self {
        Error::Core(err)
    }
}

impl Error {
    /// The error as the models extension reports it from an operation.
    ///
    /// A core error goes through `kit`'s core mapping. A model-policy
    /// refusal keeps its message, gets the code `<ns>.<variant in
    /// kebab-case>` (`models.unknown-model-preset`) and is `invalid-input`,
    /// the class rdm-extkit's table gave it while it was a core error.
    #[must_use]
    pub fn into_extension_error(self, kit: Kit) -> ExtensionError {
        match self {
            Error::Core(err) => kit.core(err),
            err => {
                let debug = format!("{err:?}");
                let variant: String = debug
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect();
                ExtensionError::new(
                    format!("{}.{}", kit.ns(), kebab(&variant)),
                    err.to_string(),
                    ErrorClass::InvalidInput,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIT: Kit = Kit::new("models");

    #[test]
    fn a_core_error_prints_and_chains_as_the_core_error_does() {
        let core = rdm_core::error::Error::Io(std::io::Error::other("disk"));
        let message = core.to_string();
        let err = Error::from(core);
        assert_eq!(err.to_string(), message);
        let source =
            std::error::Error::source(&err).expect("Error::Core passes the source through");
        assert_eq!(source.to_string(), "disk");
    }

    #[test]
    fn a_policy_refusal_keeps_its_message_code_and_class() {
        let cases = [
            (
                Error::UnknownModelPreset {
                    name: "nope".to_string(),
                    source: Some(PresetSource::Flag),
                    available: vec!["fable".to_string(), "fable-build".to_string()],
                },
                "models.unknown-model-preset",
                "unknown model preset 'nope' (from the --preset flag) — available presets: fable, fable-build",
            ),
            (
                Error::UnknownModelPreset {
                    name: "nope".to_string(),
                    source: None,
                    available: vec!["fable".to_string(), "fable-build".to_string()],
                },
                "models.unknown-model-preset",
                "unknown model preset 'nope' — available presets: fable, fable-build",
            ),
            (
                Error::StepDoesNotEscalate {
                    step: "plan".to_string(),
                },
                "models.step-does-not-escalate",
                "step 'plan' does not escalate — only plan-revise and implement-rework take an escalation count",
            ),
            (
                Error::ItemTierNotApplicable {
                    step: "implement".to_string(),
                },
                "models.item-tier-not-applicable",
                "--item-tier applies only to review-verify, not 'implement'",
            ),
        ];
        for (err, code, message) in cases {
            assert_eq!(err.to_string(), message);
            let ext = err.into_extension_error(KIT);
            assert_eq!(ext.code, code);
            assert_eq!(ext.class, ErrorClass::InvalidInput);
            assert_eq!(ext.message, message);
        }
    }

    #[test]
    fn a_core_error_maps_through_the_kit() {
        let ext = Error::from(rdm_core::error::Error::InvalidConfigValue {
            key: "models.cross_find.effort".to_string(),
            value: "max".to_string(),
            valid: "low, medium, high, xhigh".to_string(),
        })
        .into_extension_error(KIT);
        assert_eq!(ext.code, "models.invalid-config-value");
        assert_eq!(ext.class, ErrorClass::InvalidInput);
    }
}
