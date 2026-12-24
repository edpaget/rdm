//! An extension whose declared requirements are unmet is not registered,
//! its operations are not callable, and the reason is reported.
//! Extensions register in dependency order.

mod support;

use rdm_host::http::{HttpMounts, Resolved};
use rdm_host::{
    AdapterFlag, AdapterHints, AssetSpec, BodyInput, CommandHint, Error, EventDetail, EventName,
    ExtensionHost, FieldOwner, FieldReference, FieldSpec, FlagHint, Manifest, ManifestError,
    OperationSpec, Ports, RefusalReason, RouteMethod, RouteSpec, SLOTS,
};
use rdm_kernel::Store;
use rdm_kernel::kind::{
    Backlink, ContributedField, KindHooks, KindSpec, Layout, ReferenceField, Roles,
};
use rdm_kernel::store::{MemoryStore, RelPath};
use serde_json::json;
use support::ScriptedExtension;

/// An extension `name` offering `<name>.run`.
fn ext(name: &str) -> ScriptedExtension {
    ScriptedExtension::new(name).op(&format!("{name}.run"), false, |_, _| Ok(json!(null)))
}

/// Operation `name`, taking any object and returning anything, read-only.
fn plain_op(name: &str) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: format!("scripted {name}"),
        input: json!({ "type": "object" }),
        output: json!({}),
        mutates: false,
        hints: AdapterHints::default(),
        renders: Vec::new(),
        view: false,
    }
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
                edge_cache: None,
                history: None,
                writes_refused: None,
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
                edge_cache: None,
                history: None,
                writes_refused: None,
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
            view: false,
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
fn every_interface_hint_must_name_what_it_hints() {
    let spec = |hints: AdapterHints| Manifest {
        name: "gamma".to_string(),
        version: rdm_host::semver::Version::new(1, 0, 0),
        api: rdm_host::semver::VersionReq::parse("^0.1").unwrap(),
        requires: Default::default(),
        operations: vec![OperationSpec {
            name: "gamma.run".to_string(),
            summary: "run".to_string(),
            input: json!({ "type": "object", "properties": { "slug": { "type": "string" } } }),
            output: json!({ "type": "object", "properties": { "body": { "type": "string" } } }),
            mutates: false,
            hints,
            renders: Vec::new(),
            view: false,
        }],
        subscriptions: Vec::new(),
        routes: Vec::new(),
        assets: Vec::new(),
        slots: Vec::new(),
        fields: Vec::new(),
    };
    let invalid = |property: &str| {
        Err(ManifestError::InvalidHint {
            op: "gamma.run".to_string(),
            property: property.to_string(),
        })
    };
    assert_eq!(
        spec(AdapterHints::default().project("project")).check(),
        invalid("project")
    );
    assert_eq!(
        spec(AdapterHints::default().flag("tags", FlagHint::default().long("tag"))).check(),
        invalid("tags")
    );
    assert_eq!(
        spec(AdapterHints::default().body("text", BodyInput::Flag)).check(),
        invalid("text")
    );
    assert_eq!(
        spec(AdapterHints::default().conflict("slug", "nope")).check(),
        invalid("nope")
    );
    assert_eq!(
        spec(AdapterHints::default().requires("nope", "slug")).check(),
        invalid("nope")
    );
    assert_eq!(
        spec(AdapterHints::default().required_unless("slug", "nope")).check(),
        invalid("nope")
    );
    assert_eq!(
        spec(AdapterHints::default().requires_one_of("nope", &["slug"])).check(),
        invalid("nope")
    );
    assert_eq!(
        spec(AdapterHints::default().requires_one_of("slug", &["no-edit", "nope"])).check(),
        invalid("no-edit")
    );
    assert_eq!(
        spec(
            AdapterHints::default()
                .adapter_flag(AdapterFlag::ignored("no-edit", None))
                .requires_one_of("slug", &["no-edit"])
        )
        .check(),
        Ok(())
    );
    assert_eq!(
        spec(
            AdapterHints::default()
                .adapter_flag(AdapterFlag::ignored("no-edit", None))
                .conflict("slug", "no-edit")
                .requires("no-edit", "slug")
                .required_unless("slug", "no-edit")
        )
        .check(),
        Ok(())
    );
    assert_eq!(
        spec(AdapterHints::default().adapter_flag(AdapterFlag::numbered("numbered", "body", None)))
            .check(),
        Ok(())
    );
    let err =
        spec(AdapterHints::default().adapter_flag(AdapterFlag::numbered("numbered", "text", None)))
            .check()
            .unwrap_err();
    assert_eq!(
        err,
        ManifestError::InvalidOutputHint {
            op: "gamma.run".to_string(),
            property: "text".to_string()
        }
    );
    assert!(err.to_string().contains("output schema"), "{err}");
    // So does a value flag.
    assert_eq!(
        spec(AdapterHints::default().adapter_flag(AdapterFlag::value("raw", "body", None))).check(),
        Ok(())
    );
    assert_eq!(
        spec(AdapterHints::default().adapter_flag(AdapterFlag::value("raw", "text", None))).check(),
        Err(ManifestError::InvalidOutputHint {
            op: "gamma.run".to_string(),
            property: "text".to_string()
        })
    );

    // A command's `fails_when` names an output property.
    assert_eq!(
        spec(AdapterHints::default().command(CommandHint::default().fails_when("body"))).check(),
        Ok(())
    );
    assert_eq!(
        spec(AdapterHints::default().command(CommandHint::default().fails_when("broken"))).check(),
        Err(ManifestError::InvalidOutputHint {
            op: "gamma.run".to_string(),
            property: "broken".to_string()
        })
    );

    // So does its `exits_with`, which is never set beside `fails_when`.
    assert_eq!(
        spec(AdapterHints::default().command(CommandHint::default().exits_with("body"))).check(),
        Ok(())
    );
    assert_eq!(
        spec(AdapterHints::default().command(CommandHint::default().exits_with("status"))).check(),
        Err(ManifestError::InvalidOutputHint {
            op: "gamma.run".to_string(),
            property: "status".to_string()
        })
    );
    let err = spec(
        AdapterHints::default()
            .command(CommandHint::default().fails_when("body").exits_with("body")),
    )
    .check()
    .unwrap_err();
    assert_eq!(
        err,
        ManifestError::ExclusiveHints {
            op: "gamma.run".to_string(),
            first: "fails_when".to_string(),
            second: "exits_with".to_string()
        }
    );
    assert!(err.to_string().contains("`exits_with`"), "{err}");
}

#[test]
fn an_editor_bodys_no_edit_may_be_named_in_a_relation() {
    let spec = |body: BodyInput, hints: AdapterHints| Manifest {
        name: "gamma".to_string(),
        version: rdm_host::semver::Version::new(1, 0, 0),
        api: rdm_host::semver::VersionReq::parse("^0.1").unwrap(),
        requires: Default::default(),
        operations: vec![OperationSpec {
            name: "gamma.fold".to_string(),
            summary: "fold".to_string(),
            input: json!({
                "type": "object",
                "properties": { "into": { "type": "string" }, "body": { "type": "string" } }
            }),
            output: json!({}),
            mutates: false,
            hints: hints.body("body", body),
            renders: Vec::new(),
            view: false,
        }],
        subscriptions: Vec::new(),
        routes: Vec::new(),
        assets: Vec::new(),
        slots: Vec::new(),
        fields: Vec::new(),
    };
    for body in [BodyInput::Editor, BodyInput::FlagOrEditor] {
        for hints in [
            AdapterHints::default().requires("no-edit", "into"),
            AdapterHints::default().conflict("into", "no-edit"),
            AdapterHints::default().required_unless("into", "no-edit"),
            AdapterHints::default().requires_one_of("into", &["no-edit"]),
        ] {
            assert_eq!(spec(body, hints).check(), Ok(()), "{body:?}");
        }
    }
    // Beside a body no editor reads, there is no `--no-edit` to name.
    for body in [BodyInput::Flag, BodyInput::Piped] {
        assert_eq!(
            spec(body, AdapterHints::default().requires("no-edit", "into")).check(),
            Err(ManifestError::InvalidHint {
                op: "gamma.fold".to_string(),
                property: "no-edit".to_string()
            }),
            "{body:?}"
        );
    }
}

#[test]
fn a_command_hints_failure_status_and_plan_repo_freedom_round_trip() {
    let hint = CommandHint::default()
        .fails_when("broken")
        .without_plan_repo();
    let encoded = serde_json::to_value(&hint).unwrap();
    assert_eq!(
        encoded,
        json!({ "fails_when": "broken", "without_plan_repo": true })
    );
    assert_eq!(
        serde_json::from_value::<CommandHint>(encoded).unwrap(),
        hint
    );
    // Absent, neither is encoded, and an older hint decodes to neither.
    assert_eq!(
        serde_json::to_value(CommandHint::default()).unwrap(),
        json!({})
    );
    let decoded: CommandHint = serde_json::from_value(json!({ "about": "a" })).unwrap();
    assert_eq!(
        (decoded.fails_when, decoded.without_plan_repo),
        (None, false)
    );
}

#[test]
fn a_command_hints_stderr_warnings_round_trip() {
    let hint = CommandHint::default().warnings_on_stderr();
    let encoded = serde_json::to_value(&hint).unwrap();
    assert_eq!(encoded, json!({ "warnings_on_stderr": true }));
    assert_eq!(
        serde_json::from_value::<CommandHint>(encoded).unwrap(),
        hint
    );
    let decoded: CommandHint = serde_json::from_value(json!({ "about": "a" })).unwrap();
    assert!(!decoded.warnings_on_stderr);
}

#[test]
fn a_command_hints_exit_status_and_command_reference_round_trip() {
    let hint = CommandHint::default()
        .exits_with("status")
        .with_command_reference();
    let encoded = serde_json::to_value(&hint).unwrap();
    assert_eq!(
        encoded,
        json!({ "exits_with": "status", "command_reference": true })
    );
    assert_eq!(
        serde_json::from_value::<CommandHint>(encoded).unwrap(),
        hint
    );
    let decoded: CommandHint = serde_json::from_value(json!({ "about": "a" })).unwrap();
    assert_eq!(
        (decoded.exits_with, decoded.command_reference),
        (None, false)
    );
}

#[test]
fn a_local_operation_and_a_value_flag_round_trip() {
    let hints = AdapterHints::default()
        .local()
        .adapter_flag(AdapterFlag::value("raw", "value", Some("Print the value")));
    let encoded = serde_json::to_value(&hints).unwrap();
    assert_eq!(
        encoded,
        json!({
            "local": true,
            "adapter_flags": [
                { "flag": "raw", "help": "Print the value", "action": "value", "property": "value" }
            ]
        })
    );
    assert_eq!(
        serde_json::from_value::<AdapterHints>(encoded).unwrap(),
        hints
    );
    let decoded: AdapterHints = serde_json::from_value(json!({ "positional": ["a"] })).unwrap();
    assert!(!decoded.local);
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
        .skip_while(|(ext, _)| *ext == "kernel")
        .collect();
    assert_eq!(
        ops,
        [("a", "a.run"), ("b", "b.run")],
        "kernel's operations come first"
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

/// A kind `name` stored at `template`, its ID `{id}`.
fn spec(name: &'static str, layouts: &'static [Layout]) -> KindSpec {
    KindSpec {
        name,
        id: "{id}",
        layouts,
        aliases: &[],
        roles: Roles::default(),
        references: &[],
        view_check: None,
        hooks: KindHooks::default(),
        parts: None,
    }
}

/// The kind `sprocket`, at `projects/{project}/sprockets/{id}.md`.
fn sprocket() -> KindSpec {
    spec(
        "sprocket",
        &[Layout {
            name: "active",
            template: "projects/{project}/sprockets/{id}.md",
        }],
    )
}

/// The kind `flange`, at `projects/{project}/flanges/{id}.md`.
fn flange() -> KindSpec {
    spec(
        "flange",
        &[Layout {
            name: "active",
            template: "projects/{project}/flanges/{id}.md",
        }],
    )
}

/// The names of the kinds `host` registers, in order.
fn kind_names(host: &ExtensionHost<'_>) -> Vec<&'static str> {
    host.kinds().kinds().map(|kind| kind.name()).collect()
}

#[test]
fn a_declared_kind_is_registered_after_the_base_kinds() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        // `aaa` is placed before `zeta`, but given after it: kinds are
        // listed in the order their extensions are given.
        .extension(ext("zeta").kind(sprocket()).boxed())
        .extension(ext("aaa").kind(flange()).boxed())
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    assert_eq!(names(&host), ["kernel", "aaa", "zeta"]);
    assert_eq!(kind_names(&host), ["widget", "sprocket", "flange"]);

    let mut store = MemoryStore::new();
    store
        .write(
            &RelPath::new("projects/p/sprockets/s1.md").unwrap(),
            "---\ntitle: One\n---\n".to_string(),
        )
        .unwrap();
    let listed = host
        .call(
            Ports {
                store: &mut store,
                workspace: Default::default(),
                context: support::context(),
                edge_cache: None,
                history: None,
                writes_refused: None,
            },
            "doc.list",
            json!({ "project": "p", "kinds": ["sprocket"] }),
        )
        .unwrap()
        .output;
    assert_eq!(listed[0]["id"], "s1", "{listed}");
    assert_eq!(listed[0]["path"], "projects/p/sprockets/s1.md", "{listed}");

    let names: Vec<_> = host
        .into_kinds()
        .kinds()
        .map(|kind| kind.name())
        .collect::<Vec<_>>();
    assert_eq!(names, ["widget", "sprocket", "flange"]);
}

#[test]
fn an_extension_declaring_a_kind_that_cannot_register_is_refused_and_registers_nothing() {
    const ELSEWHERE: &[Layout] = &[Layout {
        name: "active",
        template: "projects/{project}/elsewhere/{id}.md",
    }];
    let mut kinds = support::kinds();
    kinds.reserve("gizmo", "a gizmo, not a document").unwrap();
    for (what, bad) in [
        (
            "a malformed template",
            spec(
                "cog",
                &[Layout {
                    name: "active",
                    template: "projects/{project}/cogs/{id",
                }],
            ),
        ),
        ("the name every registry reserves", spec("src", ELSEWHERE)),
        ("a name the base reserves", spec("gizmo", ELSEWHERE)),
        ("a base kind's name", spec("widget", ELSEWHERE)),
        ("an earlier extension's kind", spec("sprocket", ELSEWHERE)),
    ] {
        let mut host = ExtensionHost::builder(&kinds)
            .extension(ext("owner").kind(sprocket()).boxed())
            // A valid kind declared first must not survive the bad one.
            .extension(ext("gamma").kind(flange()).kind(bad).boxed())
            .extension(ext("after").kind(flange()).boxed())
            .build();
        let reason = refused(&mut host, "gamma");
        let RefusalReason::InvalidKind { kind, error } = &reason else {
            panic!("{what}: {reason}");
        };
        assert_eq!(kind, bad.name, "{what}");
        assert!(error.contains(bad.name), "{what}: {error}");
        assert!(reason.to_string().contains(bad.name), "{what}: {reason}");
        // `flange` is free for the extension given next.
        assert_eq!(names(&host), ["kernel", "after", "owner"], "{what}");
        assert_eq!(
            kind_names(&host),
            ["widget", "sprocket", "flange"],
            "{what}"
        );

        let host = ExtensionHost::builder(&kinds)
            .extension(ext("owner").kind(sprocket()).boxed())
            .extension(ext("gamma").kind(flange()).kind(bad).boxed())
            .build();
        assert_eq!(kind_names(&host), ["widget", "sprocket"], "{what}");
    }
}

#[test]
fn a_subscription_may_name_a_kind_another_extension_declares() {
    let kinds = support::kinds();
    // The owner is given after the subscriber, which does not require it.
    let host = ExtensionHost::builder(&kinds)
        .extension(
            ext("guard")
                .subscribe(EventName::Validate, &["sprocket"], EventDetail::Refs)
                .boxed(),
        )
        .extension(ext("owner").kind(sprocket()).boxed())
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    assert_eq!(names(&host), ["kernel", "guard", "owner"]);
}

#[test]
fn a_subscription_to_a_refused_extensions_kind_is_refused() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(
            ext("guard")
                .subscribe(EventName::Validate, &["sprocket"], EventDetail::Refs)
                .kind(flange())
                .boxed(),
        )
        // Refused only because `guard` is, and with it `flange`: the
        // subscription check repeats until nothing more is refused.
        .extension(
            ext("second")
                .subscribe(EventName::Validate, &["flange"], EventDetail::Refs)
                .boxed(),
        )
        .extension(ext("third").requires("second", "*").boxed())
        .extension(
            ext("owner")
                .kind(sprocket())
                .requires("absent", "^1")
                .boxed(),
        )
        .build();
    assert!(matches!(
        refused(&mut host, "owner"),
        RefusalReason::MissingRequirement { .. }
    ));
    let unknown = |kind: &str| RefusalReason::UnknownKind {
        event: EventName::Validate,
        kind: kind.to_string(),
    };
    assert_eq!(refused(&mut host, "guard"), unknown("sprocket"));
    assert_eq!(refused(&mut host, "second"), unknown("flange"));
    assert_eq!(
        refused(&mut host, "third"),
        RefusalReason::RequirementRefused {
            name: "second".to_string(),
        }
    );
    assert_eq!(names(&host), ["kernel"]);
    assert_eq!(kind_names(&host), ["widget"]);
    assert_eq!(
        host.refusals().len(),
        4,
        "each refused once: {:?}",
        host.refusals()
    );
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

/// A string field `name` contributed to `kind`.
fn field(kind: &str, name: &str) -> FieldSpec {
    FieldSpec {
        kind: kind.to_string(),
        field: name.to_string(),
        schema: json!({ "type": "string" }),
        reference: None,
    }
}

/// `spec`, holding links under relation `rel`.
fn linking(spec: FieldSpec, rel: &str) -> FieldSpec {
    let rel = rel.to_string();
    FieldSpec {
        reference: Some(FieldReference { rel }),
        ..spec
    }
}

fn conflict(kind: &str, field: &str, owner: FieldOwner) -> RefusalReason {
    RefusalReason::FieldConflict {
        kind: kind.to_string(),
        field: field.to_string(),
        owner,
    }
}

#[test]
fn a_contributed_field_is_added_to_its_kind() {
    let kinds = support::kinds();
    let host = ExtensionHost::builder(&kinds)
        .extension(
            ext("acme-dag")
                .field(linking(field("widget", "acme_blocks"), "blocks"))
                .field(field("widget", "acme_dag_note"))
                .boxed(),
        )
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let extension = "acme-dag";
    assert_eq!(
        host.kinds().kind("widget").unwrap().contributed(),
        [
            ContributedField {
                extension,
                field: "acme_blocks",
                rel: Some("blocks")
            },
            ContributedField {
                extension,
                field: "acme_dag_note",
                rel: None
            },
        ]
    );
    assert!(kinds.kind("widget").unwrap().contributed().is_empty());
}

#[test]
fn a_field_the_kind_declares_is_refused() {
    let kinds = support::kinds();
    // A kind whose own fields are named as an extension would name them.
    let owned = KindSpec {
        references: &[ReferenceField {
            field: "acme_follows",
            rel: "follows",
            relative: "sprocket/{value}",
            backlinks: Backlink::Hidden,
            link_floor: false,
        }],
        hooks: KindHooks {
            declared_keys: Some(|| &["acme_colour"]),
            ..KindHooks::NONE
        },
        ..sprocket()
    };
    for name in ["acme_follows", "acme_colour"] {
        let mut host = ExtensionHost::builder(&kinds)
            .extension(ext("owner").kind(owned).boxed())
            .extension(ext("acme").field(field("sprocket", name)).boxed())
            .build();
        let reason = refused(&mut host, "acme");
        assert_eq!(reason, conflict("sprocket", name, FieldOwner::Kind));
        assert!(
            host.kinds()
                .kind("sprocket")
                .unwrap()
                .contributed()
                .is_empty()
        );
    }
    // Every kind has `tags`, whoever would add it.
    let mut host = ExtensionHost::builder(&kinds)
        .extension(ext("tags").field(field("widget", "tags")).boxed())
        .build();
    assert!(matches!(
        refused(&mut host, "tags"),
        RefusalReason::InvalidManifest(ManifestError::InvalidField { .. })
    ));
}

#[test]
fn a_field_belongs_to_the_first_extension_given() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(
            ext("acme-dag")
                .field(field("widget", "acme_blocks"))
                .boxed(),
        )
        .extension(ext("acme-ci").field(field("widget", "acme_blocks")).boxed())
        .extension(ext("acme").field(field("widget", "acme_other")).boxed())
        .build();
    let first = || FieldOwner::Extension("acme-dag".to_string());
    assert_eq!(
        refused(&mut host, "acme-ci"),
        conflict("widget", "acme_blocks", first())
    );
    assert_eq!(names(&host), ["kernel", "acme", "acme-dag"]);

    // Whether or not the first one registers.
    let mut host = ExtensionHost::builder(&kinds)
        .extension(
            ext("acme-dag")
                .field(field("widget", "acme_blocks"))
                .requires("absent", "^1")
                .boxed(),
        )
        .extension(ext("acme-ci").field(field("widget", "acme_blocks")).boxed())
        .build();
    assert!(matches!(
        refused(&mut host, "acme-dag"),
        RefusalReason::MissingRequirement { .. }
    ));
    assert_eq!(
        refused(&mut host, "acme-ci"),
        conflict("widget", "acme_blocks", first())
    );
    assert!(
        host.kinds()
            .kind("widget")
            .unwrap()
            .contributed()
            .is_empty()
    );
}

#[test]
fn a_field_on_an_unknown_kind_is_refused() {
    let kinds = support::kinds();
    for kind in ["*", "gizmo", "sprocket"] {
        let mut host = ExtensionHost::builder(&kinds)
            .extension(ext("acme").field(field(kind, "acme_note")).boxed())
            // Its kind goes with it.
            .extension(
                ext("owner")
                    .kind(sprocket())
                    .requires("absent", "^1")
                    .boxed(),
            )
            .build();
        assert_eq!(
            refused(&mut host, "acme"),
            RefusalReason::UnknownFieldKind {
                field: "acme_note".to_string(),
                kind: kind.to_string(),
            }
        );
    }
}

#[test]
fn a_field_may_name_a_kind_a_later_extension_declares() {
    let kinds = support::kinds();
    let host = ExtensionHost::builder(&kinds)
        .extension(ext("acme").field(field("sprocket", "acme_note")).boxed())
        .extension(ext("owner").kind(sprocket()).boxed())
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let sprocket = host.kinds().kind("sprocket").unwrap();
    assert!(sprocket.contributed_field("acme_note").is_some());
}

#[test]
fn a_badly_named_field_or_relation_is_reported() {
    let kinds = support::kinds();
    let blocks = || field("widget", "acme_blocks");
    // The field, and what the reason names.
    for (spec, part) in [
        (field("widget", "blocks"), "`acme_`"),
        (field("widget", "acme"), "`acme_`"),
        (field("widget", "acmeblocks"), "`acme_`"),
        (field("widget", "acme_"), "snake_case"),
        (field("widget", "acme-blocks"), "snake_case"),
        (field("widget", "acme_Blocks"), "snake_case"),
        (linking(blocks(), "Blocks"), "kebab-case"),
        (linking(blocks(), ""), "kebab-case"),
        (linking(blocks(), "links-to"), "`links-to`"),
        (linking(blocks(), "refers-to"), "`refers-to`"),
    ] {
        let name = spec.field.clone();
        let mut host = ExtensionHost::builder(&kinds)
            .extension(ext("acme-dag").field(spec).boxed())
            .build();
        let reason = refused(&mut host, "acme-dag");
        let RefusalReason::InvalidManifest(ManifestError::InvalidField { kind, field, why }) =
            reason
        else {
            panic!("{reason:?}");
        };
        assert_eq!((kind.as_str(), &field), ("widget", &name));
        assert!(why.contains(part), "{name}: {why}");
    }

    let mut host = ExtensionHost::builder(&kinds)
        .extension(ext("acme").field(blocks()).field(blocks()).boxed())
        .build();
    assert_eq!(
        refused(&mut host, "acme"),
        RefusalReason::InvalidManifest(ManifestError::DuplicateField {
            kind: "widget".to_string(),
            field: "acme_blocks".to_string(),
        })
    );
}

#[test]
fn an_invalid_field_schema_is_reported() {
    let kinds = support::kinds();
    let spec = FieldSpec {
        schema: json!({ "pattern": "x" }),
        ..field("widget", "acme_note")
    };
    let mut host = ExtensionHost::builder(&kinds)
        .extension(ext("acme").field(spec).boxed())
        .build();
    assert!(matches!(
        refused(&mut host, "acme"),
        RefusalReason::InvalidFieldSchema { kind, field, .. }
            if kind == "widget" && field == "acme_note"
    ));
}

#[test]
fn a_slot_that_cannot_be_filled_is_reported() {
    let kinds = support::kinds();
    let with = |slots: &[(&str, &str)]| {
        let mut extension = ext("acme").op("acme.write", true, |_, _| Ok(json!({})));
        let local = OperationSpec {
            hints: AdapterHints::default().local(),
            ..plain_op("acme.local")
        };
        extension = extension.op_with(local, |_, _| Ok(json!({})));
        for (slot, op) in slots {
            extension = extension.slot(slot, op);
        }
        ExtensionHost::builder(&kinds)
            .extension(extension.boxed())
            .build()
    };
    for (slots, slot, says) in [
        (
            &[("task.head", "acme.run")][..],
            "task.head",
            "search.result",
        ),
        (&[("nav", "task.list")][..], "nav", "`task.list`"),
        (&[("nav", "acme.local")][..], "nav", "local"),
        (&[("nav", "acme.write")][..], "nav", "mutates"),
        (
            &[("task.aside", "acme.run"), ("task.aside", "acme.run")][..],
            "task.aside",
            "once",
        ),
    ] {
        let mut host = with(slots);
        let reason = refused(&mut host, "acme");
        let RefusalReason::InvalidManifest(ManifestError::InvalidSlot { slot: named, why }) =
            reason
        else {
            panic!("{reason:?}");
        };
        assert_eq!(named, slot);
        assert!(why.contains(says), "{says}: {why}");
    }
    // Every slot there is, one operation answering them all.
    let every: Vec<(&str, &str)> = SLOTS.iter().map(|slot| (*slot, "acme.run")).collect();
    let host = with(&every);
    assert_eq!(host.refusals(), &[]);
    assert_eq!(host.extensions()[1].slots.len(), 5);
}

/// `acme`, with everything a manifest can offer: an operation, a
/// subscription, a route, an asset, a slot and the field `acme_note` of
/// widgets.
fn offering_everything() -> ScriptedExtension {
    ext("acme")
        .subscribe(EventName::PreWrite, &["widget"], EventDetail::Refs)
        .route(RouteSpec::new(RouteMethod::Get, "/page", "acme.run"))
        .asset(AssetSpec::text("/app.js", "text/javascript", "let a;"))
        .slot("nav", "acme.run")
        .field(field("widget", "acme_note"))
}

#[test]
fn only_the_fields_are_taken_of_a_manifest_added_for_them() {
    let kinds = support::kinds();
    let given = || {
        let mounts = HttpMounts::new("/x", "/docs/{project}/{kind}/{id}");
        ExtensionHost::builder(&kinds).http(mounts)
    };
    let mut acme = offering_everything().boxed();
    let manifest = acme.manifest().unwrap();
    let whole = given().named_extension("acme", acme).build();
    let host = given().fields_of("acme", manifest).build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let widget = host.kinds().kind("widget").unwrap();
    assert_eq!(widget.contributed()[0].field, "acme_note");
    assert_eq!(names(&host), ["kernel", "acme"]);
    assert!(host.operation("acme.run").is_none());
    assert!(host.subscriptions().is_empty());
    assert_eq!(whole.extensions()[1].slots.len(), 1);
    assert!(host.extensions()[1].slots.is_empty());
    for path in ["/x/acme/page", "/x/acme/app.js"] {
        assert_ne!(whole.resolve("GET", path), Resolved::NotFound, "{path}");
        assert_eq!(host.resolve("GET", path), Resolved::NotFound, "{path}");
    }
}

/// What a manifest offers beside its fields still decides whether it
/// registers, so a host of its fields agrees with one of the extension.
#[test]
fn a_manifest_added_for_its_fields_is_refused_as_its_extension_is() {
    let kinds = support::kinds();
    let acme = || ext("acme").field(field("widget", "acme_note"));
    let refused_for: [(ScriptedExtension, &str); 4] = [
        (
            acme().subscribe(EventName::Validate, &["nope"], EventDetail::Refs),
            "UnknownKind",
        ),
        (
            acme().op("first.run", false, |_, _| Ok(json!(null))),
            "OperationConflict",
        ),
        (acme().requires("absent", "^1"), "MissingRequirement"),
        (acme().api("^9"), "ApiUnsupported"),
    ];
    for (extension, reason) in refused_for {
        let mut extension = extension.boxed();
        let manifest = extension.manifest().unwrap();
        let given = || ExtensionHost::builder(&kinds).extension(ext("first").boxed());
        let whole = given().named_extension("acme", extension).build();
        let fields = given().fields_of("acme", manifest).build();
        assert_eq!(fields.refusals(), whole.refusals(), "{reason}");
        let refused = format!("{:?}", fields.refusals());
        assert!(refused.contains(reason), "{refused}");
        let widget = fields.kinds().kind("widget").unwrap();
        assert!(widget.contributed().is_empty(), "{reason}");
    }
}
