//! An extension whose declared requirements are unmet is not registered,
//! its operations are not callable, and the reason is reported.
//! Extensions register in dependency order.

mod support;

use rdm_host::{
    AdapterHints, Error, EventDetail, EventName, ExtensionHost, ManifestError, OperationSpec,
    Ports, RefusalReason,
};
use rdm_kernel::store::MemoryStore;
use serde_json::json;
use support::ScriptedExtension;

/// An extension `name` offering `<name>.run`.
fn ext(name: &str) -> ScriptedExtension {
    ScriptedExtension::new(name).op(&format!("{name}.run"), false, |_, _| Ok(json!(null)))
}

fn names(host: &ExtensionHost<'_>) -> Vec<String> {
    host.extensions().iter().map(|m| m.name.clone()).collect()
}

/// Asserts `name` is not registered, its operation is not listed, calling
/// it is an unknown operation, and returns the reason it was refused.
fn refused(host: &mut ExtensionHost<'_>, name: &str) -> RefusalReason {
    assert!(
        !names(host).contains(&name.to_string()),
        "{name} registered"
    );
    let op = format!("{name}.run");
    assert!(host.operations().iter().all(|(_, spec)| spec.name != op));
    let mut store = MemoryStore::new();
    let err = host
        .call(
            Ports {
                store: &mut store,
                workspace: Default::default(),
                context: support::context(),
            },
            &op,
            json!({}),
        )
        .unwrap_err();
    assert!(matches!(err, Error::UnknownOperation { .. }), "{err}");
    let refusal = host
        .refusals()
        .iter()
        .find(|refusal| refusal.extension == name)
        .unwrap_or_else(|| panic!("no refusal reported for {name}"));
    assert!(refusal.to_string().contains(name));
    refusal.reason.clone()
}

#[test]
fn a_missing_requirement_is_reported() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(ext("gamma").requires("delta", "^1.0").boxed())
        .build();
    assert_eq!(
        refused(&mut host, "gamma"),
        RefusalReason::MissingRequirement {
            name: "delta".to_string(),
            range: "^1.0".to_string(),
        }
    );
}

#[test]
fn a_requirement_out_of_range_is_reported() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(ext("gamma").requires("delta", "^1.0").boxed())
        .extension(ext("delta").version("0.3.0").boxed())
        .build();
    assert_eq!(
        refused(&mut host, "gamma"),
        RefusalReason::RequirementVersion {
            name: "delta".to_string(),
            range: "^1.0".to_string(),
            found: "0.3.0".to_string(),
        }
    );
    assert_eq!(names(&host), ["kernel", "delta"]);
}

#[test]
fn depending_on_a_refused_extension_is_refused() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(ext("gamma").requires("delta", "^1.0").boxed())
        .extension(ext("delta").requires("epsilon", "^1.0").boxed())
        .build();
    assert!(matches!(
        refused(&mut host, "delta"),
        RefusalReason::MissingRequirement { .. }
    ));
    assert_eq!(
        refused(&mut host, "gamma"),
        RefusalReason::RequirementRefused {
            name: "delta".to_string(),
        }
    );
}

#[test]
fn a_cycle_is_reported() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(ext("alpha").requires("beta", "*").boxed())
        .extension(ext("beta").requires("alpha", "*").boxed())
        .extension(ext("gamma").boxed())
        .build();
    let chain = vec!["alpha".to_string(), "beta".to_string(), "alpha".to_string()];
    assert_eq!(
        refused(&mut host, "alpha"),
        RefusalReason::Cycle {
            chain: chain.clone()
        }
    );
    assert_eq!(refused(&mut host, "beta"), RefusalReason::Cycle { chain });
    assert_eq!(names(&host), ["kernel", "gamma"]);
}

#[test]
fn an_unsupported_api_is_reported() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(ext("gamma").api("^2.0").boxed())
        .build();
    assert_eq!(
        refused(&mut host, "gamma"),
        RefusalReason::ApiUnsupported {
            required: "^2.0".to_string(),
            host: rdm_host::API_VERSION.to_string(),
        }
    );
}

#[test]
fn a_duplicate_operation_name_is_reported() {
    let kinds = support::kinds();
    let squatter = ScriptedExtension::new("gamma")
        .op("gamma.run", false, |_, _| Ok(json!(null)))
        .op("doc.list", false, |_, _| Ok(json!(null)));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(squatter.boxed())
        .build();
    assert_eq!(
        refused(&mut host, "gamma"),
        RefusalReason::OperationConflict {
            op: "doc.list".to_string(),
            owner: "kernel".to_string(),
        }
    );
}

#[test]
fn an_operation_name_belongs_to_the_first_extension_given() {
    let kinds = support::kinds();
    // `zed` stands for a built-in, given before any executable; `aaa`
    // sorts before it, so placement order alone would have let it win.
    let squatter = ext("aaa").op("zed.run", false, |_, _| Ok(json!("aaa")));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(
            ScriptedExtension::new("zed")
                .op("zed.run", false, |_, _| Ok(json!("zed")))
                .boxed(),
        )
        .extension(squatter.boxed())
        .build();
    assert_eq!(
        refused(&mut host, "aaa"),
        RefusalReason::OperationConflict {
            op: "zed.run".to_string(),
            owner: "zed".to_string(),
        }
    );
    assert_eq!(names(&host), ["kernel", "zed"]);
    assert_eq!(host.operation("zed.run").map(|(ext, _)| ext), Some("zed"));
    let mut store = MemoryStore::new();
    let answer = host
        .call(
            Ports {
                store: &mut store,
                workspace: Default::default(),
                context: support::context(),
            },
            "zed.run",
            json!({}),
        )
        .unwrap();
    assert_eq!(answer.output, json!("zed"));
}

#[test]
fn an_extension_requiring_one_refused_for_an_operation_conflict_is_refused() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        // The owner is itself refused; its operation names stay claimed.
        .extension(ext("zed").requires("absent", "^1").boxed())
        .extension(
            ext("aaa")
                .op("zed.run", false, |_, _| Ok(json!(null)))
                .boxed(),
        )
        .extension(ext("bbb").requires("aaa", "*").boxed())
        .build();
    assert!(matches!(
        refused(&mut host, "zed"),
        RefusalReason::MissingRequirement { .. }
    ));
    assert_eq!(
        refused(&mut host, "aaa"),
        RefusalReason::OperationConflict {
            op: "zed.run".to_string(),
            owner: "zed".to_string(),
        }
    );
    assert_eq!(
        refused(&mut host, "bbb"),
        RefusalReason::RequirementRefused {
            name: "aaa".to_string(),
        }
    );
    assert_eq!(names(&host), ["kernel"]);
}

#[test]
fn a_duplicate_extension_is_reported() {
    let kinds = support::kinds();
    let host = ExtensionHost::builder(&kinds)
        .extension(ext("gamma").boxed())
        .extension(ext("gamma").version("2.0.0").boxed())
        .build();
    assert_eq!(names(&host), ["kernel", "gamma"]);
    assert_eq!(host.extensions()[1].version.to_string(), "1.0.0");
    assert_eq!(host.refusals()[0].reason, RefusalReason::DuplicateExtension);
}

#[test]
fn a_valid_copy_after_a_refused_one_is_reported_as_a_duplicate() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(ext("gamma").api("^9.0").boxed())
        .extension(ext("gamma").version("2.0.0").boxed())
        .build();
    assert_eq!(names(&host), ["kernel"]);
    refused(&mut host, "gamma");
    let reasons: Vec<(&str, &RefusalReason)> = host
        .refusals()
        .iter()
        .map(|refusal| (refusal.extension.as_str(), &refusal.reason))
        .collect();
    assert_eq!(
        reasons,
        [
            (
                "gamma",
                &RefusalReason::ApiUnsupported {
                    required: "^9.0".to_string(),
                    host: rdm_host::API_VERSION.to_string(),
                }
            ),
            ("gamma", &RefusalReason::DuplicateExtension),
        ]
    );
}

#[test]
fn an_invalid_hint_is_reported() {
    let kinds = support::kinds();
    let hinted = ScriptedExtension::new("gamma").op_with(
        OperationSpec {
            name: "gamma.run".to_string(),
            summary: "run".to_string(),
            input: json!({ "type": "object", "properties": { "slug": { "type": "string" } } }),
            output: json!({}),
            mutates: false,
            hints: AdapterHints {
                positional: vec!["name".to_string()],
                ..AdapterHints::default()
            },
            renders: Vec::new(),
        },
        |_, _| Ok(json!(null)),
    );
    let mut host = ExtensionHost::builder(&kinds)
        .extension(hinted.boxed())
        .build();
    assert_eq!(
        refused(&mut host, "gamma"),
        RefusalReason::InvalidManifest(ManifestError::InvalidHint {
            op: "gamma.run".to_string(),
            property: "name".to_string(),
        })
    );
}

#[test]
fn a_badly_named_operation_is_reported() {
    let kinds = support::kinds();
    let host = ExtensionHost::builder(&kinds)
        .extension(
            ScriptedExtension::new("gamma")
                .op("Run", false, |_, _| Ok(json!(null)))
                .boxed(),
        )
        .build();
    assert_eq!(
        host.refusals()[0].reason,
        RefusalReason::InvalidManifest(ManifestError::InvalidOperationName {
            op: "Run".to_string(),
        })
    );
}

#[test]
fn extensions_register_in_dependency_order() {
    let kinds = support::kinds();
    let host = ExtensionHost::builder(&kinds)
        .extension(ext("b").requires("a", "^1").boxed())
        .extension(ext("a").boxed())
        .build();
    assert_eq!(names(&host), ["kernel", "a", "b"]);
    assert!(host.refusals().is_empty());
    let ops: Vec<(&str, &str)> = host
        .operations()
        .into_iter()
        .map(|(ext, spec)| (ext, spec.name.as_str()))
        .collect();
    assert_eq!(
        &ops[4..],
        [("a", "a.run"), ("b", "b.run")],
        "kernel's four operations come first"
    );
}

#[test]
fn ties_are_broken_by_name() {
    let kinds = support::kinds();
    let host = ExtensionHost::builder(&kinds)
        .extension(ext("zeta").boxed())
        .extension(ext("mu").requires("zeta", "*").boxed())
        .extension(ext("alpha").boxed())
        .build();
    assert_eq!(names(&host), ["kernel", "alpha", "zeta", "mu"]);
}

#[test]
fn subscription_to_unknown_kind_is_refused() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(
            ext("guard")
                .subscribe(
                    EventName::Validate,
                    &["widget", "sprocket"],
                    EventDetail::Refs,
                )
                .boxed(),
        )
        .build();
    assert_eq!(
        refused(&mut host, "guard"),
        RefusalReason::UnknownKind {
            event: EventName::Validate,
            kind: "sprocket".to_string(),
        }
    );
    assert!(host.subscriptions().is_empty());
}

#[test]
fn empty_subscription_is_refused() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(
            ext("guard")
                .subscribe(EventName::PreWrite, &[], EventDetail::Refs)
                .boxed(),
        )
        .build();
    assert_eq!(
        refused(&mut host, "guard"),
        RefusalReason::InvalidManifest(ManifestError::EmptySubscription {
            event: EventName::PreWrite,
        })
    );
}

#[test]
fn duplicate_subscription_is_refused() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(
            ext("guard")
                .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
                .subscribe(EventName::Validate, &["widget"], EventDetail::Full)
                .boxed(),
        )
        .build();
    assert_eq!(
        refused(&mut host, "guard"),
        RefusalReason::InvalidManifest(ManifestError::DuplicateSubscription {
            event: EventName::Validate,
        })
    );
}

#[test]
fn subscriptions_are_listed_in_registration_order() {
    let kinds = support::kinds();
    let host = ExtensionHost::builder(&kinds)
        .extension(
            ext("zeta")
                .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
                .boxed(),
        )
        .extension(
            ext("alpha")
                .subscribe(EventName::PreWrite, &["widget"], EventDetail::Full)
                .subscribe(EventName::PostWrite, &["widget"], EventDetail::Refs)
                .boxed(),
        )
        .build();
    let listed: Vec<(&str, EventName)> = host
        .subscriptions()
        .into_iter()
        .map(|(extension, subscription)| (extension, subscription.event))
        .collect();
    assert_eq!(
        listed,
        [
            ("alpha", EventName::PreWrite),
            ("alpha", EventName::PostWrite),
            ("zeta", EventName::Validate),
        ]
    );
}
