#![warn(missing_docs)]
//! rdm-extkit: the glue rdm's built-in extensions share.
//!
//! Every first-party extension crate (`rdm-ext-<family>`) wraps existing
//! `rdm_core` functions as host operations, and each needs the same few
//! pieces around those calls: decoding a validated input into a typed
//! struct, parsing the CLI's string values with `FromStr`, serialising the
//! output, mapping a core error to an [`ExtensionError`] with one class
//! table, and the JSON Schema fragments operation specs are written in.
//! This crate holds them once.
//!
//! It is a library, not an extension: it implements no [`rdm_host::Extension`]
//! and is not named `rdm-ext-*`. Extension crates may depend on it; it never
//! depends on an extension crate, so extension crates still never depend on
//! each other.

use std::collections::BTreeMap;
use std::str::FromStr;

use rdm_core::error::Error as CoreError;
use rdm_host::semver::{Version, VersionReq};
use rdm_host::{AdapterHints, ErrorClass, ExtensionError, Manifest, OperationSpec, Subscription};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The helpers of one extension, which namespace every error code they
/// make with the extension's name (`tasks.invalid-input`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kit {
    ns: &'static str,
}

impl Kit {
    /// The helpers of extension `ns`.
    #[must_use]
    pub const fn new(ns: &'static str) -> Kit {
        Kit { ns }
    }

    /// The extension's name, the namespace of its error codes.
    #[must_use]
    pub const fn ns(self) -> &'static str {
        self.ns
    }

    /// An `invalid-input` error carrying `message`.
    #[must_use]
    pub fn invalid_input(self, message: impl Into<String>) -> ExtensionError {
        ExtensionError::new(
            format!("{}.invalid-input", self.ns),
            message,
            ErrorClass::InvalidInput,
        )
    }

    /// Decodes `raw` into `T` (a `deny_unknown_fields` struct, typically).
    ///
    /// # Errors
    ///
    /// An `invalid-input` error when `raw` does not decode.
    pub fn input<T: DeserializeOwned>(self, raw: Value) -> Result<T, ExtensionError> {
        serde_json::from_value(raw).map_err(|err| self.invalid_input(err.to_string()))
    }

    /// Parses `value`, when present, with `T`'s `FromStr`.
    ///
    /// # Errors
    ///
    /// An `invalid-input` error carrying the parse error's message.
    pub fn parse<T: FromStr>(self, value: Option<String>) -> Result<Option<T>, ExtensionError>
    where
        T::Err: std::fmt::Display,
    {
        value
            .map(|value| {
                value
                    .parse::<T>()
                    .map_err(|err| self.invalid_input(err.to_string()))
            })
            .transpose()
    }

    /// `value` as a JSON value.
    ///
    /// # Errors
    ///
    /// An `internal` error when `value` does not serialise.
    pub fn output(self, value: impl Serialize) -> Result<Value, ExtensionError> {
        serde_json::to_value(value).map_err(|err| {
            ExtensionError::new(
                format!("{}.serialize", self.ns),
                err.to_string(),
                ErrorClass::Internal,
            )
        })
    }

    /// A core error as this extension reports it: the core error's message,
    /// the code `<ns>.<variant in kebab-case>`, and the class
    /// [`class_of`] gives it.
    #[must_use]
    pub fn core(self, err: CoreError) -> ExtensionError {
        let debug = format!("{err:?}");
        let variant: String = debug
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        let class = class_of(&err);
        ExtensionError::new(
            format!("{}.{}", self.ns, kebab(&variant)),
            err.to_string(),
            class,
        )
    }

    /// An error for an anyhow-style failure outside the core error type
    /// (a transcript read, a config load): `<ns>.<code>`, `internal`.
    #[must_use]
    pub fn internal(self, code: &str, message: impl Into<String>) -> ExtensionError {
        ExtensionError::new(format!("{}.{code}", self.ns), message, ErrorClass::Internal)
    }

    /// The error for an operation this extension does not offer.
    #[must_use]
    pub fn unknown_operation(self, op: &str) -> ExtensionError {
        ExtensionError::new(
            format!("{}.unknown-operation", self.ns),
            format!("the {} extension has no operation `{op}`", self.ns),
            ErrorClass::NotFound,
        )
    }

    /// The extension's manifest: named after it, at `version` (the crate's
    /// `CARGO_PKG_VERSION`), on host API `^0.1`, declaring `operations` and
    /// no subscriptions.
    ///
    /// # Errors
    ///
    /// An `internal` error when `version` is not a semver version.
    pub fn manifest(
        self,
        version: &str,
        operations: Vec<OperationSpec>,
    ) -> Result<Manifest, ExtensionError> {
        self.manifest_with(version, operations, Vec::new())
    }

    /// [`manifest`](Self::manifest), subscribing to `subscriptions`.
    ///
    /// # Errors
    ///
    /// As [`manifest`](Self::manifest).
    pub fn manifest_with(
        self,
        version: &str,
        operations: Vec<OperationSpec>,
        subscriptions: Vec<Subscription>,
    ) -> Result<Manifest, ExtensionError> {
        let internal = |err: String| self.internal("manifest", err);
        Ok(Manifest {
            name: self.ns.to_string(),
            version: Version::parse(version).map_err(|err| internal(err.to_string()))?,
            api: VersionReq::parse("^0.1").map_err(|err| internal(err.to_string()))?,
            requires: BTreeMap::new(),
            operations,
            subscriptions,
        })
    }
}

/// `CamelCase` as `kebab-case`.
#[must_use]
pub fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The status class of a core error, from one table: a missing thing is
/// `not-found`; a duplicate, stale or state conflict is `conflict`; a gate
/// refusal or refused write is `refused`; a parse or validation failure of
/// what the caller passed is `invalid-input`; anything else `internal`.
#[must_use]
pub fn class_of(err: &CoreError) -> ErrorClass {
    use CoreError as E;
    match err {
        E::ConfigNotFound
        | E::ProjectNotFound(_)
        | E::RoadmapNotFound(_)
        | E::PhaseNotFound(_)
        | E::TaskNotFound(_)
        | E::PlanNotFound(_)
        | E::PlanImplementsMissing(_)
        | E::PlanSupersedesMissing(_)
        | E::ReviewImplementsMissing(_)
        | E::ReviewNotFound(_)
        | E::ReviewTargetMissing(_)
        | E::RunNotFound(_)
        | E::CommentNotFound { .. }
        | E::ChangeRevisionNotFound(_)
        | E::ChangeBaseNotFound(_)
        | E::SourceRevisionNotFound { .. }
        | E::SourcePathNotFound { .. }
        | E::BodyAtRevisionMissing { .. }
        | E::RevisionUnknown { .. }
        | E::ProjectSourceRepoMissing(_) => ErrorClass::NotFound,
        E::AlreadyInitialized
        | E::DuplicateSlug(_)
        | E::PlanExists(_)
        | E::TaskAlreadyConsolidated(_)
        | E::CyclicDependency(_)
        | E::RoadmapHasIncompletePhases(_)
        | E::RunNotOpen { .. }
        | E::RunUnitAlreadyOpen { .. }
        | E::RunNoOpenUnit(_)
        | E::RunUnitMismatch { .. }
        | E::ReviewNotDraft(_)
        | E::ReviewNotSubmitted(_)
        | E::ReviewClosed { .. }
        | E::ReviewInvalidTransition { .. }
        | E::ReviewOpenComments { .. }
        | E::StartHeadAlreadyRecorded { .. }
        | E::PhaseEstimateConflict(_)
        | E::StaleWrite { .. }
        | E::ChangesetPathOverwritten { .. }
        | E::ChangesetDeletePathRecreated { .. } => ErrorClass::Conflict,
        E::GateNoApprovedPlan(_)
        | E::GateNoApprovedChangeReview { .. }
        | E::GateWorktreeDirty { .. }
        | E::GateWorktreeUnobservable { .. }
        | E::GateStaleChangeReview { .. }
        | E::GateFollowUpChain { .. }
        | E::GateOverrideGateDisabled
        | E::RepoRequiresNewerRdm { .. }
        | E::BodyClobberRefused
        | E::MinRdmVersionTooNew { .. }
        | E::WriteRefused { .. } => ErrorClass::Refused,
        E::InvalidChangeRevisionInput(_)
        | E::TaskMergeIntoSelf(_)
        | E::TaskMergeNoSources
        | E::PlanImplementsInvalidKind(_)
        | E::PlanSupersedesInvalidKind(_)
        | E::PlanSupersedesSelf(_)
        | E::ReviewImplementsInvalidKind(_)
        | E::ReviewImplementsNotApplicable(_)
        | E::ReviewImplementsNoApprovedPlan(_)
        | E::ReviewImplementsAmbiguous { .. }
        | E::ReviewFollowsNotApplicable(_)
        | E::ReviewFollowsNotAChange { .. }
        | E::ReviewFollowsImplementsMismatch { .. }
        | E::ChangeFollowUpNotAncestor { .. }
        | E::ChangeFollowUpEmptyRange { .. }
        | E::GateOverrideEmptyReason
        | E::ReviewSourceItemMismatch { .. }
        | E::ReviewSourceBranchChanged { .. }
        | E::ReviewSourceDetached { .. }
        | E::RunOutcomeEmpty
        | E::RunRoundModelEmpty
        | E::RunStopReasonEmpty
        | E::InvalidAppliedCommit(_)
        | E::CommentDocOutOfScope(_)
        | E::CommentDocNotApplicable
        | E::ReviewMissingVerdict(_)
        | E::ReviewEmpty(_)
        | E::InvalidReviewTargetRef(_)
        | E::InvalidBacklinkTarget { .. }
        | E::InvalidCommentDocRef(_)
        | E::QuoteNotFound { .. }
        | E::QuoteAmbiguous { .. }
        | E::QuoteOccurrenceOutOfRange { .. }
        | E::LineRangeOutOfRange { .. }
        | E::LineAnchorNotApplicable(_)
        | E::LineAnchorWithQuote
        | E::LineAnchorMustBeDerived
        | E::QuoteOutsideChangedHunks { .. }
        | E::ChangeTargetHasNoDocument(_)
        | E::UnregisteredKind(_)
        | E::ChangePathNotInRevision { .. }
        | E::ChangePathNotLinkable { .. }
        | E::ChangePathNotAFile { .. }
        | E::ChangeHeadNotInSource { .. }
        | E::ChangeEmptyReviewedRange { .. }
        | E::ChangeNoMergeBase { .. }
        | E::ChangeTipUnresolvable { .. }
        | E::ChangeQuoteNeedsPath
        | E::ChangePathNeedsQuote
        | E::CommentAnchorStateWithAnchor
        | E::CommentPathNotApplicable(_)
        | E::CommentDocumentNotApplicable(_)
        | E::CommentDocumentWithAnchor
        | E::CommentDocumentIsChange(_)
        | E::ChangeAnchorNeedsSource
        | E::SourcePathNotAFile { .. }
        | E::ReservedRoadmapSlug(_)
        | E::ProjectNotSpecified
        | E::InvalidPath(_)
        | E::InvalidPhaseSelection(_)
        | E::InvalidConfigValue { .. }
        | E::UnknownModelPreset { .. }
        | E::StepDoesNotEscalate { .. }
        | E::ItemTierNotApplicable { .. }
        | E::KeyNotProjectScopable { .. }
        | E::UnknownConfigKey { .. }
        | E::RetiredConfigKey { .. }
        | E::ConfigKeyGlobalOnly { .. }
        | E::InvalidConfigBool { .. }
        | E::EmptyVerifyCommand
        | E::InvalidQuickFilters { .. }
        | E::EmptyTitle
        | E::InvalidTag(_)
        | E::ConflictingUpdate { .. }
        | E::ProjectSourceUpdateEmpty(_) => ErrorClass::InvalidInput,
        _ => ErrorClass::Internal,
    }
}

/// Adapter hints mirroring the derived CLI: `positional` names the inputs
/// the command takes positionally, `body` the one that is the document
/// body, and `project` defaults from `RDM_PROJECT`.
#[must_use]
pub fn hints(positional: &[&str], body: Option<&str>) -> AdapterHints {
    AdapterHints {
        positional: positional.iter().map(ToString::to_string).collect(),
        env: BTreeMap::from([("project".to_string(), "RDM_PROJECT".to_string())]),
        body: body.map(ToString::to_string),
    }
}

/// JSON Schema fragments operation specs are written in.
pub mod schema {
    use serde_json::{Value, json};

    /// A string.
    #[must_use]
    pub fn string() -> Value {
        json!({ "type": "string" })
    }

    /// An array of strings.
    #[must_use]
    pub fn strings() -> Value {
        json!({ "type": "array", "items": { "type": "string" } })
    }

    /// A project name: a non-empty string.
    #[must_use]
    pub fn project() -> Value {
        json!({ "type": "string", "minLength": 1 })
    }

    /// A slug, stem or id: a non-empty string.
    #[must_use]
    pub fn slug() -> Value {
        json!({ "type": "string", "minLength": 1 })
    }

    /// A boolean.
    #[must_use]
    pub fn boolean() -> Value {
        json!({ "type": "boolean" })
    }

    /// An integer, at least `minimum`.
    #[must_use]
    pub fn integer(minimum: i64) -> Value {
        json!({ "type": "integer", "minimum": minimum })
    }

    /// One of `values`.
    #[must_use]
    pub fn enum_of(values: &[&str]) -> Value {
        json!({ "enum": values })
    }

    /// A closed object of `properties`, `required` naming the ones it
    /// must carry.
    #[must_use]
    pub fn object(required: &[&str], properties: Value) -> Value {
        json!({
            "type": "object",
            "required": required,
            "additionalProperties": false,
            "properties": properties,
        })
    }

    /// An open object carrying at least the keys `required`.
    #[must_use]
    pub fn object_with(required: &[&str]) -> Value {
        json!({ "type": "object", "required": required })
    }

    /// An array of `items`.
    #[must_use]
    pub fn array_of(items: Value) -> Value {
        json!({ "type": "array", "items": items })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    const KIT: Kit = Kit::new("demo");

    #[test]
    fn kebab_splits_on_capitals() {
        assert_eq!(kebab("TaskNotFound"), "task-not-found");
        assert_eq!(kebab("Io"), "io");
        assert_eq!(kebab("already"), "already");
    }

    #[test]
    fn class_of_maps_one_variant_per_class() {
        assert_eq!(
            class_of(&CoreError::TaskNotFound("x".to_string())),
            ErrorClass::NotFound
        );
        assert_eq!(
            class_of(&CoreError::DuplicateSlug("x".to_string())),
            ErrorClass::Conflict
        );
        assert_eq!(
            class_of(&CoreError::GateNoApprovedPlan("x".to_string())),
            ErrorClass::Refused
        );
        assert_eq!(class_of(&CoreError::EmptyTitle), ErrorClass::InvalidInput);
        assert_eq!(
            class_of(&CoreError::Git("boom".to_string())),
            ErrorClass::Internal
        );
    }

    #[test]
    fn a_core_error_keeps_its_message_and_gets_a_namespaced_kebab_code() {
        let err = KIT.core(CoreError::TaskNotFound("x".to_string()));
        assert_eq!(err.code, "demo.task-not-found");
        assert_eq!(err.class, ErrorClass::NotFound);
        assert_eq!(
            err.message,
            CoreError::TaskNotFound("x".to_string()).to_string()
        );
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Demo {
        #[allow(dead_code)]
        slug: String,
    }

    #[test]
    fn input_refuses_an_unknown_field() {
        let err = KIT
            .input::<Demo>(json!({ "slug": "a", "extra": 1 }))
            .unwrap_err();
        assert_eq!(err.code, "demo.invalid-input");
        assert_eq!(err.class, ErrorClass::InvalidInput);
        assert!(err.message.contains("extra"), "{}", err.message);
        assert!(KIT.input::<Demo>(json!({ "slug": "a" })).is_ok());
    }

    #[test]
    fn parse_refuses_a_bad_value_as_invalid_input() {
        assert_eq!(KIT.parse::<u32>(Some("7".to_string())).unwrap(), Some(7));
        assert_eq!(KIT.parse::<u32>(None).unwrap(), None);
        let err = KIT.parse::<u32>(Some("x".to_string())).unwrap_err();
        assert_eq!(err.class, ErrorClass::InvalidInput);
    }
}
