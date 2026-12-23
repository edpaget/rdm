//! An operation as a command: how a spec, its schema and its hints become
//! parameters, how their text becomes the operation's input, how a schema
//! violation names its argument, and how output renders generically.

mod support;

use std::collections::BTreeMap;

use rdm_host::adapter::{
    CommandShape, Conflicting, FORMAT_CONTEXT, Generic, InputError, Param, ParamKind, ParamSource,
    Raw, ShapeError, printed_format,
};
use rdm_host::{
    AdapterAction, AdapterFlag, AdapterHints, BodyInput, CallContext, CommandHint, Error,
    ExtensionHost, FlagHint, OperationSpec, RenderFormat,
};
use serde_json::{Value, json};
use support::ScriptedExtension;

fn spec(name: &str, input: Value, hints: AdapterHints) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: format!("{name} summary"),
        input,
        output: json!({}),
        mutates: false,
        hints,
        renders: Vec::new(),
        view: false,
    }
}

/// The fixture's `greet`, plus a body and a list and a number.
fn greet() -> OperationSpec {
    spec(
        "acme.greet",
        json!({
            "type": "object",
            "required": ["name", "project", "text"],
            "additionalProperties": false,
            "properties": {
                "name": { "type": "string", "minLength": 1, "description": "Who to greet" },
                "project": { "type": "string" },
                "level": { "enum": ["low", "high"] },
                "count": { "type": "integer", "minimum": 1 },
                "ratio": { "type": ["number", "null"] },
                "loud": { "type": "boolean" },
                "tags": { "type": "array", "items": { "type": "string" } },
                "due_date": { "type": "string" },
                "meta": { "type": "object" },
                "text": { "type": "string" }
            }
        }),
        AdapterHints {
            positional: vec!["name".to_string()],
            env: BTreeMap::from([("project".to_string(), "RDM_PROJECT".to_string())]),
            body: Some("text".to_string()),
            ..AdapterHints::default()
        },
    )
}

fn shape() -> CommandShape {
    CommandShape::new(&greet(), &["format", "no-index", "help"]).unwrap()
}

fn values(texts: &[&str]) -> Raw {
    Raw::Values(texts.iter().map(ToString::to_string).collect())
}

fn raw(entries: &[(&str, Raw)]) -> BTreeMap<String, Raw> {
    entries
        .iter()
        .map(|(property, raw)| (property.to_string(), raw.clone()))
        .collect()
}

#[test]
fn a_hinted_spec_is_shaped_as_a_command() {
    let shape = shape();
    assert_eq!(shape.op, "acme.greet");
    assert_eq!(
        (shape.group.as_str(), shape.verb.as_str()),
        ("acme", "greet")
    );
    assert_eq!(shape.summary, "acme.greet summary");
    let order: Vec<&str> = shape.params.iter().map(|p| p.property.as_str()).collect();
    assert_eq!(
        order,
        [
            "name", "text", "count", "due_date", "level", "loud", "meta", "project", "ratio",
            "tags"
        ],
        "positionals, then the body, then the flags by property name"
    );
    assert_eq!(
        shape.param("name").unwrap(),
        &Param {
            property: "name".to_string(),
            flag: "name".to_string(),
            source: ParamSource::Positional(0),
            kind: ParamKind::Text,
            required: true,
            possible_values: None,
            env: None,
            env_yields: false,
            help: Some("Who to greet".to_string()),
            comma_separated: false,
            multiple_values: false,
            default: None,
            value_name_hint: None,
            hyphen_values: false,
            short: None,
        }
    );
    let body = shape.param("text").unwrap();
    assert_eq!(
        (body.flag.as_str(), body.source, body.required),
        ("body", ParamSource::Body, true)
    );
    let project = shape.param("project").unwrap();
    assert_eq!(project.env.as_deref(), Some("RDM_PROJECT"));
    assert!(project.required);
    let level = shape.param("level").unwrap();
    assert_eq!(level.kind, ParamKind::Text);
    assert_eq!(
        level.possible_values.as_deref(),
        Some(&["low".to_string(), "high".to_string()][..])
    );
    assert_eq!(shape.param("count").unwrap().kind, ParamKind::Integer);
    assert_eq!(shape.param("ratio").unwrap().kind, ParamKind::Number);
    assert_eq!(shape.param("loud").unwrap().kind, ParamKind::Switch);
    assert_eq!(
        shape.param("tags").unwrap().kind,
        ParamKind::List(Box::new(ParamKind::Text))
    );
    assert_eq!(shape.param("meta").unwrap().kind, ParamKind::Json);
    let due = shape.param("due_date").unwrap();
    assert_eq!(
        (due.flag.as_str(), due.argument()),
        ("due-date", "--due-date".to_string())
    );
    assert_eq!(shape.param("name").unwrap().argument(), "<NAME>");
    assert_eq!(body.argument(), "--body");
}

#[test]
fn a_boolean_takes_a_value_unless_it_is_an_optional_flag_with_no_env() {
    let input = json!({
        "type": "object",
        "required": ["must"],
        "properties": {
            "must": { "type": "boolean" },
            "from_env": { "type": "boolean" },
            "first": { "type": "boolean" },
            "plain": { "type": "boolean" }
        }
    });
    let shape = CommandShape::new(
        &spec(
            "acme.flags",
            input,
            AdapterHints {
                positional: vec!["first".to_string()],
                env: BTreeMap::from([("from_env".to_string(), "ACME_FROM_ENV".to_string())]),
                body: None,
                ..AdapterHints::default()
            },
        ),
        &[],
    )
    .unwrap();
    for property in ["must", "from_env", "first"] {
        let param = shape.param(property).unwrap();
        assert_eq!(param.kind, ParamKind::Boolean, "{property}");
        assert_eq!(
            param.possible_values,
            Some(vec!["true".to_string(), "false".to_string()]),
            "{property}"
        );
    }
    assert_eq!(shape.param("plain").unwrap().kind, ParamKind::Switch);
}

#[test]
fn a_required_property_the_schema_does_not_declare_is_an_untyped_parameter() {
    let shape = CommandShape::new(
        &spec(
            "acme.write",
            json!({ "type": "object", "required": ["action", "id"] }),
            AdapterHints::default(),
        ),
        &[],
    )
    .unwrap();
    let action = shape.param("action").unwrap();
    assert_eq!(
        (action.kind.clone(), action.required, action.source),
        (ParamKind::JsonOrText, true, ParamSource::Flag)
    );
    let input = shape
        .input(&raw(&[
            ("action", values(&["put"])),
            ("id", values(&["{\"a\":1}"])),
        ]))
        .unwrap();
    assert_eq!(input, json!({ "action": "put", "id": { "a": 1 } }));
}

#[test]
fn an_input_with_no_type_is_shaped_and_one_of_another_type_is_not() {
    assert!(CommandShape::new(&spec("acme.any", json!({}), AdapterHints::default()), &[]).is_ok());
    assert_eq!(
        CommandShape::new(
            &spec(
                "acme.list",
                json!({ "type": "array" }),
                AdapterHints::default()
            ),
            &[]
        )
        .unwrap_err(),
        ShapeError::InputNotObject {
            op: "acme.list".to_string()
        }
    );
}

#[test]
fn each_shape_error() {
    let object = |properties: Value, required: &[&str]| json!({ "type": "object", "properties": properties, "required": required });
    let positional = |names: &[&str]| AdapterHints {
        positional: names.iter().map(ToString::to_string).collect(),
        ..AdapterHints::default()
    };
    let cases: Vec<(OperationSpec, ShapeError)> = vec![
        (
            spec(
                "acme.a",
                object(json!({ "Bad Name": {} }), &[]),
                AdapterHints::default(),
            ),
            ShapeError::UnflaggableProperty {
                op: "acme.a".to_string(),
                property: "Bad Name".to_string(),
            },
        ),
        (
            spec(
                "acme.b",
                object(json!({ "due-date": {}, "due_date": {} }), &[]),
                AdapterHints::default(),
            ),
            ShapeError::FlagClash {
                op: "acme.b".to_string(),
                flag: "due-date".to_string(),
                first: "due-date".to_string(),
                second: "due_date".to_string(),
            },
        ),
        (
            spec(
                "acme.c",
                object(json!({ "format": {} }), &[]),
                AdapterHints::default(),
            ),
            ShapeError::ReservedFlag {
                op: "acme.c".to_string(),
                property: "format".to_string(),
                flag: "format".to_string(),
            },
        ),
        (
            spec(
                "acme.d",
                object(json!({ "a": {}, "b": {} }), &["b"]),
                positional(&["a", "b"]),
            ),
            ShapeError::OptionalBeforeRequired {
                op: "acme.d".to_string(),
                optional: "a".to_string(),
                required: "b".to_string(),
            },
        ),
        (
            spec(
                "acme.e",
                object(
                    json!({ "a": { "type": "array", "items": { "type": "string" } }, "b": {} }),
                    &[],
                ),
                positional(&["a", "b"]),
            ),
            ShapeError::ListPositionalNotLast {
                op: "acme.e".to_string(),
                property: "a".to_string(),
            },
        ),
        (
            spec(
                "acme.f",
                object(json!({ "text": {} }), &[]),
                AdapterHints {
                    positional: vec!["text".to_string()],
                    body: Some("text".to_string()),
                    ..AdapterHints::default()
                },
            ),
            ShapeError::BodyIsPositional {
                op: "acme.f".to_string(),
                property: "text".to_string(),
            },
        ),
    ];
    for (spec, expected) in cases {
        let err = CommandShape::new(&spec, &["format", "no-index", "help", "body"]).unwrap_err();
        assert_eq!(err, expected);
        assert!(err.to_string().contains(&spec.name), "{err}");
    }
    // A property the adapter cannot flag is fine as a positional or the
    // body, and `body` is reserved only for a property that is not the body.
    let fine = spec(
        "acme.g",
        object(json!({ "Odd": {}, "body": {} }), &[]),
        AdapterHints {
            positional: vec!["Odd".to_string()],
            body: Some("body".to_string()),
            ..AdapterHints::default()
        },
    );
    CommandShape::new(&fine, &["body"]).unwrap();
}

/// A task-create-like operation stating its whole interface in hints.
fn interface() -> OperationSpec {
    spec(
        "acme.create",
        json!({
            "type": "object",
            "required": ["project", "slug", "from"],
            "properties": {
                "project": { "type": "string" },
                "slug": { "type": "string" },
                "priority": { "enum": ["low", "medium"], "default": "medium" },
                "tags": { "type": "array", "items": { "type": "string" } },
                "labels": { "type": "array", "items": { "type": "string" } },
                "from": { "type": "array", "items": { "type": "string" } },
                "start_commit": { "type": "string" },
                "quiet": { "type": "boolean", "default": false },
                "body": { "type": "string" }
            }
        }),
        AdapterHints::default()
            .positional(&["slug"])
            .project("project")
            .body("body", BodyInput::Editor)
            .flag(
                "labels",
                FlagHint::default().long("label").comma_separated(false),
            )
            .flag("from", FlagHint::default().multiple_values())
            .flag("start_commit", FlagHint::default().value_name("SHA"))
            .conflict("tags", "labels")
            .conflict("quiet", "numbered")
            .adapter_flag(AdapterFlag::ignored("no-plan-review", Some("Deprecated")))
            .adapter_flag(AdapterFlag::context(
                "override-gate",
                "gate.override",
                Some("REASON"),
                None,
            ))
            .adapter_flag(AdapterFlag::numbered("numbered", "body", None))
            .command(
                CommandHint::default()
                    .alias("new")
                    .about("Long help")
                    .group_about("Manage acme"),
            ),
    )
}

#[test]
fn every_interface_hint_reaches_the_shape() {
    let shape = CommandShape::new(&interface(), &["format", "help", "body"]).unwrap();
    assert_eq!(shape.path, ["acme", "create"]);
    assert_eq!(shape.verb, "create");
    assert_eq!(shape.aliases, ["new"]);
    assert_eq!(shape.about.as_deref(), Some("Long help"));
    assert_eq!(shape.group_about.as_deref(), Some("Manage acme"));
    assert_eq!(shape.body_input, BodyInput::Editor);
    assert!(shape.is_command());

    let project = shape.param("project").unwrap();
    assert_eq!(shape.project.as_deref(), Some("project"));
    assert!(!project.required, "the adapter resolves the project");
    assert_eq!(project.source, ParamSource::Flag);

    let priority = shape.param("priority").unwrap();
    assert_eq!(priority.default.as_deref(), Some("medium"));
    assert!(!priority.required);
    assert_eq!(
        shape.param("quiet").unwrap().default,
        None,
        "a switch has no default"
    );

    let tags = shape.param("tags").unwrap();
    assert!(tags.comma_separated && !tags.multiple_values);
    let labels = shape.param("labels").unwrap();
    assert_eq!(labels.flag, "label");
    assert!(!labels.comma_separated);
    let from = shape.param("from").unwrap();
    assert!(from.comma_separated && from.multiple_values && from.required);
    let start = shape.param("start_commit").unwrap();
    assert_eq!(
        (start.flag.as_str(), start.value_name()),
        ("start-commit", "SHA".to_string())
    );
    assert!(!shape.param("slug").unwrap().comma_separated);

    assert_eq!(
        shape.conflicts,
        vec![
            [
                Conflicting::Property("tags".to_string()),
                Conflicting::Property("labels".to_string())
            ],
            [
                Conflicting::Property("quiet".to_string()),
                Conflicting::AdapterFlag("numbered".to_string())
            ],
        ]
    );
    assert_eq!(shape.adapter_flags.len(), 3);
    assert!(shape.adapter_flag("override-gate").unwrap().takes_value());
    assert_eq!(
        shape.adapter_flag("override-gate").unwrap().action,
        AdapterAction::Context {
            key: "gate.override".to_string(),
            value_name: Some("REASON".to_string())
        }
    );
    assert_eq!(
        shape
            .numbered()
            .map(|(flag, property)| (flag.flag.as_str(), property)),
        Some(("numbered", "body"))
    );
}

#[test]
fn a_command_hint_places_the_command() {
    let place = |path: &[&str]| {
        let mut spec = spec(
            "acme.overview",
            json!({ "type": "object", "properties": {} }),
            AdapterHints::default().command(CommandHint::default().path(path)),
        );
        spec.summary = "Overview".to_string();
        CommandShape::new(&spec, &[])
    };
    let top = place(&["list"]).unwrap();
    assert_eq!(
        (top.path.clone(), top.verb.as_str()),
        (vec!["list".to_string()], "list")
    );
    let moved = place(&["board", "show"]).unwrap();
    assert_eq!(moved.path, ["board", "show"]);
    assert_eq!(moved.group, "acme", "the group stays the operation's");
    let none = place(&[]).unwrap();
    assert!(!none.is_command());
    assert_eq!(none.verb, "overview");
    for bad in [&["a", "b", "c"][..], &["Bad"][..], &["a b"][..]] {
        assert_eq!(
            place(bad).unwrap_err(),
            ShapeError::InvalidPath {
                op: "acme.overview".to_string(),
                path: bad.iter().map(ToString::to_string).collect()
            }
        );
    }
}

#[test]
fn a_command_hints_failure_status_and_plan_repo_freedom_reach_the_shape() {
    let shape = |command: CommandHint| {
        CommandShape::new(
            &spec(
                "acme.check",
                json!({ "type": "object", "properties": {} }),
                AdapterHints::default().command(command),
            ),
            &[],
        )
        .unwrap()
    };
    let plain = shape(CommandHint::default());
    assert_eq!((plain.fails_when, plain.without_plan_repo), (None, false));
    let hinted = shape(
        CommandHint::default()
            .fails_when("broken")
            .without_plan_repo(),
    );
    assert_eq!(hinted.fails_when.as_deref(), Some("broken"));
    assert!(hinted.without_plan_repo);
    assert!(!plain.warnings_on_stderr);
    assert!(
        shape(CommandHint::default().warnings_on_stderr()).warnings_on_stderr,
        "warnings_on_stderr reaches the shape"
    );
    assert!(!plain.local);
    let local = CommandShape::new(
        &spec(
            "acme.check",
            json!({ "type": "object", "properties": {} }),
            AdapterHints::default().local(),
        ),
        &[],
    )
    .unwrap();
    assert!(local.local, "local reaches the shape");
    assert_eq!(
        (plain.exits_with.clone(), plain.command_reference),
        (None, false)
    );
    let status = shape(
        CommandHint::default()
            .exits_with("status")
            .with_command_reference(),
    );
    assert_eq!(status.exits_with.as_deref(), Some("status"));
    assert!(
        status.command_reference,
        "command_reference reaches the shape"
    );
}

#[test]
fn a_value_flag_names_the_output_property_it_prints() {
    let shape = CommandShape::new(
        &spec(
            "acme.get",
            json!({ "type": "object", "properties": {} }),
            AdapterHints::default().adapter_flag(AdapterFlag::value("raw", "value", None)),
        ),
        &[],
    )
    .unwrap();
    assert_eq!(
        shape
            .value()
            .map(|(flag, property)| (flag.flag.as_str(), property)),
        Some(("raw", "value"))
    );
    assert!(!shape.adapter_flag("raw").unwrap().takes_value());
    assert_eq!(shape.numbered(), None);
}

#[test]
fn an_env_default_yields_exactly_where_its_parameter_conflicts() {
    let shape = CommandShape::new(
        &spec(
            "acme.cost",
            json!({
                "type": "object",
                "properties": {
                    "session": { "type": "string" },
                    "workflow_run": { "type": "string" },
                    "label": { "type": "string" },
                    "other": { "type": "string" }
                }
            }),
            AdapterHints::default()
                .env("session", "ACME_SESSION")
                .env("label", "ACME_LABEL")
                .conflict("session", "workflow_run"),
        ),
        &[],
    )
    .unwrap();
    let yields = |property: &str| shape.param(property).unwrap().env_yields;
    // An env-hinted parameter in a conflict yields; one in none, and a
    // conflicting one with no env hint, do not.
    assert!(yields("session"));
    assert!(!yields("label"));
    assert!(!yields("workflow_run"));
    assert!(!yields("other"));
    assert_eq!(
        shape.param("session").unwrap().env.as_deref(),
        Some("ACME_SESSION")
    );
}

/// A promote-like operation: a body and `--no-edit` read only with `into`.
fn fold(body: BodyInput, hints: AdapterHints) -> Result<CommandShape, ShapeError> {
    CommandShape::new(
        &spec(
            "acme.fold",
            json!({
                "type": "object",
                "properties": { "into": { "type": "string" }, "body": { "type": "string" } }
            }),
            hints.body("body", body),
        ),
        &[],
    )
}

#[test]
fn an_editor_bodys_no_edit_may_be_named_in_a_relation() {
    let prop = |name: &str| Conflicting::Property(name.to_string());
    let no_edit = || Conflicting::AdapterFlag("no-edit".to_string());
    let shape = fold(
        BodyInput::Editor,
        AdapterHints::default()
            .requires("body", "into")
            .requires("no-edit", "into")
            .conflict("into", "no-edit"),
    )
    .unwrap();
    assert_eq!(
        shape.requires,
        vec![[prop("body"), prop("into")], [no_edit(), prop("into")]]
    );
    assert_eq!(shape.conflicts, vec![[prop("into"), no_edit()]]);
    assert!(
        fold(
            BodyInput::FlagOrEditor,
            AdapterHints::default().requires_one_of("into", &["no-edit"])
        )
        .is_ok()
    );
    // Beside a body no editor reads there is no `--no-edit`.
    for body in [BodyInput::Flag, BodyInput::Piped] {
        assert_eq!(
            fold(body, AdapterHints::default().requires("no-edit", "into")).unwrap_err(),
            ShapeError::UnknownConflict {
                op: "acme.fold".to_string(),
                name: "no-edit".to_string()
            },
            "{body:?}"
        );
    }
}

#[test]
fn a_body_reads_as_its_requiredness_says_unless_hinted() {
    let body_of = |required: &[&str], hints: AdapterHints| {
        CommandShape::new(
            &spec(
                "acme.body",
                json!({ "type": "object", "required": required, "properties": { "text": { "type": "string" } } }),
                hints,
            ),
            &[],
        )
        .unwrap()
        .body_input
    };
    let body = || AdapterHints {
        body: Some("text".to_string()),
        ..AdapterHints::default()
    };
    assert_eq!(body_of(&["text"], body()), BodyInput::Piped);
    assert_eq!(body_of(&[], body()), BodyInput::Flag);
    assert_eq!(
        body_of(
            &["text"],
            AdapterHints::default().body("text", BodyInput::Flag)
        ),
        BodyInput::Flag
    );
    assert_eq!(
        body_of(&[], AdapterHints::default().body("text", BodyInput::Editor)),
        BodyInput::Editor
    );
    assert_eq!(body_of(&[], AdapterHints::default()), BodyInput::Flag);
    assert_eq!(
        body_of(
            &[],
            AdapterHints::default().body("text", BodyInput::FlagOrEditor)
        ),
        BodyInput::FlagOrEditor
    );
}

/// A review-comment-like operation: a flag-or-editor body and a quote whose
/// values may start with `-`, and a mode that needs a quote or a line.
fn comment(hints: AdapterHints) -> Result<CommandShape, ShapeError> {
    CommandShape::new(
        &spec(
            "acme.comment",
            json!({
                "type": "object",
                "properties": {
                    "quote": { "type": "string" },
                    "line": { "type": "string" },
                    "mode": { "type": "string" },
                    "no_edit": { "type": "boolean" },
                    "body": { "type": "string" }
                }
            }),
            hints,
        ),
        &["help"],
    )
}

#[test]
fn a_flag_or_editor_body_adds_no_edit_and_refuses_a_property_spelled_so() {
    let hints = || {
        AdapterHints::default()
            .body("body", BodyInput::FlagOrEditor)
            .flag("no_edit", FlagHint::default().long("skip"))
    };
    let shape = comment(hints()).unwrap();
    assert_eq!(shape.body_input, BodyInput::FlagOrEditor);
    assert!(BodyInput::FlagOrEditor.edits() && BodyInput::Editor.edits());
    assert!(!BodyInput::Flag.edits() && !BodyInput::Piped.edits());
    // `--no-edit` is the adapter's, so neither a property nor an adapter
    // flag may be spelled so.
    assert_eq!(
        comment(AdapterHints::default().body("body", BodyInput::FlagOrEditor)).unwrap_err(),
        ShapeError::NoEditClash {
            op: "acme.comment".to_string(),
            property: "no_edit".to_string()
        }
    );
    assert_eq!(
        comment(hints().adapter_flag(AdapterFlag::ignored("no-edit", None))).unwrap_err(),
        ShapeError::AdapterFlagClash {
            op: "acme.comment".to_string(),
            flag: "no-edit".to_string()
        }
    );
}

#[test]
fn hyphen_values_and_requires_one_of_reach_the_shape() {
    let shape = comment(
        AdapterHints::default()
            .body("body", BodyInput::Flag)
            .flag("quote", FlagHint::default().hyphen_values())
            .flag("body", FlagHint::default().hyphen_values())
            .requires_one_of("mode", &["quote", "line"]),
    )
    .unwrap();
    assert!(shape.param("quote").unwrap().hyphen_values);
    assert!(shape.param("body").unwrap().hyphen_values);
    assert!(!shape.param("line").unwrap().hyphen_values);
    let prop = |name: &str| Conflicting::Property(name.to_string());
    assert_eq!(
        shape.requires_one_of,
        vec![(prop("mode"), vec![prop("quote"), prop("line")])]
    );
    for hints in [
        AdapterHints::default().requires_one_of("nope", &["quote"]),
        AdapterHints::default().requires_one_of("mode", &["quote", "nope"]),
    ] {
        let err = comment(hints).unwrap_err();
        assert_eq!(
            err,
            ShapeError::UnknownConflict {
                op: "acme.comment".to_string(),
                name: "nope".to_string()
            }
        );
        assert!(err.to_string().contains("requires-one-of"), "{err}");
    }
}

#[test]
fn each_interface_shape_error() {
    let object = json!({
        "type": "object",
        "properties": { "no_edit": { "type": "boolean" }, "title": { "type": "string" }, "body": {} }
    });
    let case = |hints: AdapterHints| {
        CommandShape::new(&spec("acme.x", object.clone(), hints), &["format", "help"]).unwrap_err()
    };
    let op = || "acme.x".to_string();
    assert_eq!(
        case(AdapterHints::default().adapter_flag(AdapterFlag::ignored("Bad", None))),
        ShapeError::InvalidAdapterFlag {
            op: op(),
            flag: "Bad".to_string()
        }
    );
    for taken in ["title", "format", "body"] {
        assert_eq!(
            case(AdapterHints::default().adapter_flag(AdapterFlag::ignored(taken, None))),
            ShapeError::AdapterFlagClash {
                op: op(),
                flag: taken.to_string()
            },
            "{taken}"
        );
    }
    assert_eq!(
        case(
            AdapterHints::default()
                .adapter_flag(AdapterFlag::ignored("same", None))
                .adapter_flag(AdapterFlag::ignored("same", None))
        ),
        ShapeError::AdapterFlagClash {
            op: op(),
            flag: "same".to_string()
        }
    );
    assert_eq!(
        case(
            AdapterHints::default()
                .body("body", BodyInput::Editor)
                .flag("no_edit", FlagHint::default().long("skip"))
                .adapter_flag(AdapterFlag::ignored("no-edit", None))
        ),
        ShapeError::AdapterFlagClash {
            op: op(),
            flag: "no-edit".to_string()
        }
    );
    assert_eq!(
        case(AdapterHints::default().body("body", BodyInput::Editor)),
        ShapeError::NoEditClash {
            op: op(),
            property: "no_edit".to_string()
        }
    );
    assert_eq!(
        case(AdapterHints::default().conflict("title", "nope")),
        ShapeError::UnknownConflict {
            op: op(),
            name: "nope".to_string()
        }
    );
    for error in [
        case(AdapterHints::default().adapter_flag(AdapterFlag::ignored("Bad", None))),
        case(AdapterHints::default().body("body", BodyInput::Editor)),
        case(AdapterHints::default().conflict("nope", "title")),
    ] {
        assert!(error.to_string().contains("acme.x"), "{error}");
    }
    // Respelled out of the way, the same property is fine beside an editor
    // body.
    CommandShape::new(
        &spec(
            "acme.x",
            object.clone(),
            AdapterHints::default()
                .body("body", BodyInput::Editor)
                .flag("no_edit", FlagHint::default().long("skip")),
        ),
        &[],
    )
    .unwrap();
}

/// A renumber-like operation: `stem` needs `to` (and `to` needs `stem`),
/// and `stem` is required unless `order` is given.
fn renumber(required: &[&str], hints: AdapterHints) -> Result<CommandShape, ShapeError> {
    CommandShape::new(
        &spec(
            "acme.renumber",
            json!({
                "type": "object",
                "required": required,
                "properties": {
                    "stem": { "type": "string" },
                    "to": { "type": "integer" },
                    "order": { "type": "array", "items": { "type": "string" } }
                }
            }),
            hints
                .positional(&["stem"])
                .adapter_flag(AdapterFlag::ignored("quiet", None)),
        ),
        &["help"],
    )
}

#[test]
fn requires_and_required_unless_pairs_reach_the_shape() {
    let shape = renumber(
        &[],
        AdapterHints::default()
            .requires("stem", "to")
            .requires("quiet", "to")
            .required_unless("stem", "order"),
    )
    .unwrap();
    let prop = |name: &str| Conflicting::Property(name.to_string());
    assert_eq!(
        shape.requires,
        vec![
            [prop("stem"), prop("to")],
            [Conflicting::AdapterFlag("quiet".to_string()), prop("to")]
        ]
    );
    assert_eq!(shape.required_unless, vec![[prop("stem"), prop("order")]]);
    assert!(shape.conflicts.is_empty());
    assert!(!shape.param("stem").unwrap().required);

    let op = || "acme.renumber".to_string();
    assert_eq!(
        renumber(&[], AdapterHints::default().requires("stem", "nope")).unwrap_err(),
        ShapeError::UnknownConflict {
            op: op(),
            name: "nope".to_string()
        }
    );
    assert_eq!(
        renumber(
            &[],
            AdapterHints::default().required_unless("nope", "order")
        )
        .unwrap_err(),
        ShapeError::UnknownConflict {
            op: op(),
            name: "nope".to_string()
        }
    );
    let err = renumber(
        &["stem"],
        AdapterHints::default().required_unless("stem", "order"),
    )
    .unwrap_err();
    assert_eq!(
        err,
        ShapeError::RequiredUnlessRequired {
            op: op(),
            property: "stem".to_string()
        }
    );
    assert!(err.to_string().contains("acme.renumber"), "{err}");
    // A requires pair on a required property is fine: it only adds a need.
    renumber(&["stem"], AdapterHints::default().requires("stem", "to")).unwrap();
}

#[test]
fn a_short_spelling_round_trips_and_reaches_a_flag_alone() {
    let hint = FlagHint::default().short('m');
    let text = serde_json::to_value(&hint).unwrap();
    assert_eq!(text, json!({ "short": "m" }));
    assert_eq!(serde_json::from_value::<FlagHint>(text).unwrap(), hint);

    let shape = comment(
        AdapterHints::default()
            .body("body", BodyInput::Flag)
            .positional(&["mode"])
            .flag("quote", FlagHint::default().short('q'))
            .flag("line", FlagHint::default().short('7'))
            .flag("mode", FlagHint::default().short('m'))
            .flag("body", FlagHint::default().short('b')),
    )
    .unwrap();
    assert_eq!(shape.param("quote").unwrap().short, Some('q'));
    assert_eq!(shape.param("line").unwrap().short, Some('7'));
    assert_eq!(
        shape.param("mode").unwrap().short,
        None,
        "a positional has no short spelling"
    );
    assert_eq!(shape.param("body").unwrap().short, None, "nor has the body");
}

#[test]
fn an_unusable_or_shared_short_spelling_is_no_command() {
    let unusable = |short: char, property: &str| ShapeError::UnusableShort {
        op: "acme.comment".to_string(),
        property: property.to_string(),
        short,
    };
    for short in ['h', 'V', '-', 'é', ' '] {
        let err = comment(AdapterHints::default().flag("quote", FlagHint::default().short(short)))
            .unwrap_err();
        assert_eq!(err, unusable(short, "quote"));
        assert!(err.to_string().contains("not `h` or `V`"), "{err}");
    }
    let shared = comment(
        AdapterHints::default()
            .flag("line", FlagHint::default().short('x'))
            .flag("quote", FlagHint::default().short('x')),
    )
    .unwrap_err();
    assert_eq!(shared, unusable('x', "quote"));
}

#[test]
fn hints_round_trip_and_old_hints_still_parse() {
    let hints = interface().hints;
    let text = serde_json::to_value(&hints).unwrap();
    assert_eq!(
        text["adapter_flags"][1],
        json!({ "flag": "override-gate", "action": "context", "key": "gate.override", "value_name": "REASON" })
    );
    assert_eq!(text["body_input"], json!("editor"));
    assert!(
        text.get("requires").is_none() && text.get("required_unless").is_none(),
        "empty pairs are not written"
    );
    assert_eq!(serde_json::from_value::<AdapterHints>(text).unwrap(), hints);
    let paired = AdapterHints::default()
        .requires("a", "b")
        .required_unless("c", "d");
    let text = serde_json::to_value(&paired).unwrap();
    assert_eq!(
        text,
        json!({ "requires": [["a", "b"]], "required_unless": [["c", "d"]] })
    );
    assert_eq!(
        serde_json::from_value::<AdapterHints>(text).unwrap(),
        paired
    );
    let review = AdapterHints::default()
        .body("body", BodyInput::FlagOrEditor)
        .flag("quote", FlagHint::default().hyphen_values())
        .requires_one_of("mode", &["quote", "line"]);
    let text = serde_json::to_value(&review).unwrap();
    assert_eq!(
        text,
        json!({
            "body": "body",
            "body_input": "flag-or-editor",
            "flags": { "quote": { "hyphen_values": true } },
            "requires_one_of": [["mode", ["quote", "line"]]]
        })
    );
    assert_eq!(
        serde_json::from_value::<AdapterHints>(text).unwrap(),
        review
    );
    assert_eq!(
        serde_json::to_value(FlagHint::default()).unwrap(),
        json!({}),
        "hyphen_values is not written when false"
    );
    let old: AdapterHints =
        serde_json::from_value(json!({ "positional": ["a"], "body": "b" })).unwrap();
    assert_eq!(
        old,
        AdapterHints {
            positional: vec!["a".to_string()],
            body: Some("b".to_string()),
            ..AdapterHints::default()
        }
    );
    assert_eq!(
        serde_json::to_value(AdapterHints::default()).unwrap(),
        json!({})
    );
}

#[test]
fn each_kind_converts_its_text() {
    let shape = shape();
    let input = shape
        .input(&raw(&[
            ("name", values(&["World"])),
            ("project", values(&["p"])),
            ("level", values(&["high"])),
            ("count", values(&["2"])),
            ("ratio", values(&["0.5"])),
            ("loud", Raw::Switch),
            ("tags", values(&["a", "b"])),
            ("due_date", values(&["2026-12-31"])),
            ("meta", values(&[r#"{"k":[1]}"#])),
            ("text", values(&["hi"])),
        ]))
        .unwrap();
    assert_eq!(
        input,
        json!({
            "name": "World", "project": "p", "level": "high", "count": 2, "ratio": 0.5,
            "loud": true, "tags": ["a", "b"], "due_date": "2026-12-31",
            "meta": { "k": [1] }, "text": "hi"
        })
    );
    assert_eq!(shape.input(&BTreeMap::new()).unwrap(), json!({}));
}

#[test]
fn text_that_is_not_its_kind_is_an_error_naming_the_argument() {
    let shape = shape();
    let errors = shape
        .input(&raw(&[
            ("count", values(&["abc"])),
            ("ratio", values(&["x"])),
            ("meta", values(&["{"])),
        ]))
        .unwrap_err();
    assert_eq!(errors.len(), 3);
    assert_eq!(
        errors[0],
        InputError {
            property: "count".to_string(),
            argument: "--count".to_string(),
            value: "abc".to_string(),
            expected: "an integer".to_string(),
        }
    );
    assert_eq!(errors[0].to_string(), "--count: `abc` is not an integer");
    // In parameter order: `meta` before `ratio`.
    assert!(
        errors[1]
            .to_string()
            .starts_with("--meta: `{` is not valid JSON"),
        "{}",
        errors[1]
    );
    assert_eq!(errors[2].to_string(), "--ratio: `x` is not a number");
    let errors = shape
        .input(&raw(&[("count", values(&["1.5"]))]))
        .unwrap_err();
    assert_eq!(errors[0].property, "count");
}

#[test]
fn an_enum_of_other_values_reads_them_back_as_json() {
    let shape = CommandShape::new(
        &spec(
            "acme.pick",
            json!({ "type": "object", "properties": { "n": { "enum": [1, 2] }, "m": { "enum": ["a", 3] } } }),
            AdapterHints::default(),
        ),
        &[],
    )
    .unwrap();
    let n = shape.param("n").unwrap();
    assert_eq!(
        n.possible_values,
        Some(vec!["1".to_string(), "2".to_string()])
    );
    let input = shape
        .input(&raw(&[("n", values(&["2"])), ("m", values(&["a"]))]))
        .unwrap();
    assert_eq!(input, json!({ "n": 2, "m": "a" }));
}

#[test]
fn a_pointer_names_its_parameter() {
    let shape = shape();
    assert_eq!(shape.param_for("/count").unwrap().property, "count");
    assert_eq!(shape.param_for("/tags/0").unwrap().property, "tags");
    assert_eq!(shape.param_for("/text").unwrap().argument(), "--body");
    assert!(shape.param_for("").is_none());
    assert!(shape.param_for("/nope").is_none());
}

#[test]
fn check_input_refuses_what_call_would_without_running_anything() {
    let kinds = support::kinds();
    let extension = ScriptedExtension::new("acme").op_with(greet(), |_, _| Ok(json!({})));
    let calls = extension.calls();
    let host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    host.check_input(
        "acme.greet",
        &json!({ "name": "W", "project": "p", "text": "t" }),
    )
    .unwrap();
    match host
        .check_input(
            "acme.greet",
            &json!({ "name": "W", "project": "p", "count": 0 }),
        )
        .unwrap_err()
    {
        Error::InvalidInput { op, violations } => {
            assert_eq!(op, "acme.greet");
            let pointers: Vec<&str> = violations.iter().map(|v| v.pointer.as_str()).collect();
            assert_eq!(pointers, ["/text", "/count"]);
            assert_eq!(violations[1].problem, "expected at least 1, found 0");
        }
        other => panic!("expected invalid input, got {other:?}"),
    }
    assert!(matches!(
        host.check_input("acme.nope", &json!({})).unwrap_err(),
        Error::UnknownOperation { .. }
    ));
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn an_array_of_objects_is_a_table_with_the_schemas_columns() {
    let schema = json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": { "id": {}, "title": {}, "done": {}, "owner": {} }
        }
    });
    let output = json!([
        { "id": "item-1", "title": "Item | one", "done": false, "extra": ["a", 1, null] },
        { "id": "item-2", "title": "Item\ntwo", "done": true, "owner": null, "extra": { "x": 1 } }
    ]);
    let generic = Generic::from_output(&schema, &output);
    assert_eq!(
        generic,
        Generic::Table {
            columns: ["done", "extra", "id", "owner", "title"]
                .map(String::from)
                .to_vec(),
            rows: vec![
                ["false", "a, 1, ", "item-1", "", "Item | one"]
                    .map(String::from)
                    .to_vec(),
                ["true", "{\"x\":1}", "item-2", "", "Item\ntwo"]
                    .map(String::from)
                    .to_vec(),
            ],
        }
    );
    assert_eq!(
        generic.markdown(),
        "| done | extra | id | owner | title |\n\
         | --- | --- | --- | --- | --- |\n\
         | false | a, 1,  | item-1 |  | Item \\| one |\n\
         | true | {\"x\":1} | item-2 |  | Item two |\n"
    );
    let (columns, rows) = generic.columns_and_rows();
    assert_eq!(columns.len(), 5);
    assert_eq!(rows.len(), 2);
}

#[test]
fn a_table_reads_as_padded_columns() {
    let generic = Generic::Table {
        columns: vec!["id".to_string(), "title".to_string()],
        rows: vec![
            vec!["a".to_string(), "First".to_string()],
            vec!["longer".to_string(), "Second".to_string()],
        ],
    };
    assert_eq!(
        generic.human(),
        "id      title\na       First\nlonger  Second\n"
    );
}

#[test]
fn a_documents_contributed_fields_are_entries_of_its_record() {
    let blocks = json!({ "extension": "acme-dag", "field": "acme_blocks",
                         "value": ["rdm:task/a", "rdm:task/b"] });
    let weight = json!({ "extension": "acme-dag", "field": "acme_weight", "value": 3 });
    let output = json!({ "slug": "t", "contributed": [blocks, weight] });
    assert_eq!(
        Generic::from_output(&json!({}), &output).human(),
        "acme_blocks (acme-dag): rdm:task/a, rdm:task/b\nacme_weight (acme-dag): 3\nslug: t\n"
    );
    // Another extension's own property of the name is a value like any other.
    let output = json!({ "contributed": 3 });
    assert_eq!(
        Generic::from_output(&json!({}), &output).human(),
        "contributed: 3\n"
    );
}

#[test]
fn an_object_is_a_record() {
    let generic = Generic::from_output(
        &json!({}),
        &json!({ "id": "n1", "count": 2, "tags": ["a", "b"], "none": null }),
    );
    assert_eq!(
        generic,
        Generic::Record(vec![
            ("count".to_string(), "2".to_string()),
            ("id".to_string(), "n1".to_string()),
            ("none".to_string(), String::new()),
            ("tags".to_string(), "a, b".to_string()),
        ])
    );
    assert_eq!(generic.human(), "count: 2\nid: n1\nnone: \ntags: a, b\n");
    assert_eq!(
        generic.markdown(),
        "- **count:** 2\n- **id:** n1\n- **none:** \n- **tags:** a, b\n"
    );
    assert_eq!(
        generic.columns_and_rows().0,
        vec!["Field".to_string(), "Value".to_string()]
    );
}

#[test]
fn scalars_lists_and_nothing() {
    let list = Generic::from_output(&json!({}), &json!(["a", 2, true]));
    assert_eq!(
        list,
        Generic::List(["a", "2", "true"].map(String::from).to_vec())
    );
    assert_eq!(list.human(), "a\n2\ntrue\n");
    assert_eq!(list.markdown(), "- a\n- 2\n- true\n");
    assert_eq!(list.columns_and_rows().0, vec!["Value".to_string()]);

    let text = Generic::from_output(&json!({}), &json!("hello"));
    assert_eq!(text, Generic::Text("hello".to_string()));
    assert_eq!(text.human(), "hello\n");
    assert_eq!(Generic::from_output(&json!({}), &json!(3)).human(), "3\n");

    for empty in [json!(null), json!([]), json!({})] {
        let generic = Generic::from_output(&json!({}), &empty);
        assert_eq!(generic, Generic::Empty, "{empty}");
        assert_eq!(generic.human(), "(none)\n");
        assert_eq!(generic.markdown(), "(none)\n");
        assert!(generic.columns_and_rows().1.is_empty());
    }
}

#[test]
fn an_operation_reads_how_its_own_output_is_printed() {
    let read = |entry: Value| {
        let context = CallContext::new(None)
            .with_entry(FORMAT_CONTEXT, entry)
            .unwrap();
        printed_format(&context, "acme.list")
    };
    for (name, format) in [
        ("human", RenderFormat::Human),
        ("table", RenderFormat::Table),
        ("markdown", RenderFormat::Markdown),
    ] {
        assert_eq!(
            read(json!({ "operation": "acme.list", "format": name })),
            Some(format)
        );
        assert_eq!(
            read(json!({ "operation": "acme.show", "format": name })),
            None,
            "the entry of another operation, {name}"
        );
    }
    for entry in [
        json!({ "operation": "acme.list", "format": "json" }),
        json!({ "operation": "acme.list", "format": "yaml" }),
        json!({ "operation": "acme.list", "format": 1 }),
        json!({ "operation": "acme.list" }),
        json!({ "format": "human" }),
        json!("human"),
        json!(["acme.list", "human"]),
        Value::Null,
    ] {
        assert_eq!(read(entry.clone()), None, "{entry}");
    }
    assert_eq!(printed_format(&CallContext::new(None), "acme.list"), None);
}
