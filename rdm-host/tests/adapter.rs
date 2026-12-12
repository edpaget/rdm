//! An operation as a command: how a spec, its schema and its hints become
//! parameters, how their text becomes the operation's input, how a schema
//! violation names its argument, and how output renders generically.

mod support;

use std::collections::BTreeMap;

use rdm_host::adapter::{
    CommandShape, Generic, InputError, Param, ParamKind, ParamSource, Raw, ShapeError,
};
use rdm_host::{AdapterHints, Error, ExtensionHost, OperationSpec};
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
            help: Some("Who to greet".to_string()),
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
        "| Field | Value |\n| --- | --- |\n| count | 2 |\n| id | n1 |\n| none |  |\n| tags | a, b |\n"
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
