//! The JSON Schema subset: every supported keyword passes what it allows
//! and fails what it does not, at the right pointer, and registration
//! refuses a schema outside the subset.

mod support;

use rdm_host::schema::{Schema, SchemaError};
use rdm_host::{AdapterHints, ExtensionHost, OperationSpec, RefusalReason};
use rdm_kernel::frontmatter::read_values;
use serde_json::{Value, json};
use support::ScriptedExtension;

fn compile(schema: Value) -> Schema {
    Schema::compile(&schema).unwrap()
}

/// The `pointer: problem` lines `value` fails `schema` with.
fn failures(schema: &Schema, value: Value) -> Vec<String> {
    schema
        .validate(&value)
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn type_accepts_one_name_or_several() {
    let string = compile(json!({ "type": "string" }));
    assert!(failures(&string, json!("x")).is_empty());
    assert_eq!(
        failures(&string, json!(3)),
        ["(root): expected string, found number"]
    );

    let nullable = compile(json!({ "type": ["object", "null"] }));
    assert!(failures(&nullable, json!(null)).is_empty());
    assert!(failures(&nullable, json!({})).is_empty());
    assert_eq!(
        failures(&nullable, json!([])),
        ["(root): expected object or null, found array"]
    );
}

#[test]
fn integer_admits_whole_numbers_only() {
    let integer = compile(json!({ "type": "integer" }));
    assert!(failures(&integer, json!(3)).is_empty());
    assert!(failures(&integer, json!(3.0)).is_empty());
    assert_eq!(
        failures(&integer, json!(3.5)),
        ["(root): expected integer, found number"]
    );
    let number = compile(json!({ "type": "number" }));
    assert!(failures(&number, json!(3.5)).is_empty());
    let boolean = compile(json!({ "type": "boolean" }));
    assert!(failures(&boolean, json!(true)).is_empty());
    assert_eq!(failures(&boolean, json!("true")).len(), 1);
}

#[test]
fn a_frontmatter_value_is_typed_by_the_schema() {
    // The YAML written, the schema, and the JSON it is read as.
    for (written, schema, read) in [
        ("1.10", json!({ "type": "string" }), json!("1.10")),
        ("1.10", json!({}), json!("1.10")),
        ("1.10", json!({ "type": "number" }), json!(1.1)),
        ("7", json!({ "type": "integer" }), json!(7)),
        ("-7", json!({ "type": ["string", "integer"] }), json!(-7)),
        ("'7'", json!({ "type": "integer" }), json!("7")),
        ("!!str 7", json!({ "type": "integer" }), json!("7")),
        ("0755", json!({ "type": "integer" }), json!("0755")),
        ("1e999", json!({ "type": "number" }), json!("1e999")),
        (".inf", json!({ "type": "number" }), json!(".inf")),
        ("nan", json!({ "type": "number" }), json!("nan")),
        (
            "18446744073709551615",
            json!({ "type": "integer" }),
            json!(u64::MAX),
        ),
        ("soon", json!({ "type": "integer" }), json!("soon")),
        ("true", json!({ "type": "boolean" }), json!(true)),
        ("true", json!({ "type": "string" }), json!("true")),
        ("yes", json!({ "type": "boolean" }), json!("yes")),
        ("2", json!({ "enum": [1, 2, "x"] }), json!(2)),
        ("true", json!({ "enum": [1, 2] }), json!("true")),
        ("false", json!({ "const": false }), json!(false)),
        ("~", json!({ "type": "string" }), json!(null)),
        (
            "[1, '1', {a: 1, b: 1}]",
            json!({ "items": {
                "type": ["integer", "object"],
                "properties": { "a": { "type": "integer" } },
                "additionalProperties": { "type": "string" }
            } }),
            json!([1, "1", { "a": 1, "b": "1" }]),
        ),
    ] {
        let values = read_values(&format!("a: {written}\n")).unwrap();
        let value = values[0].1.as_ref().unwrap();
        assert_eq!(
            compile(schema.clone()).read(value),
            read,
            "{written} by {schema}"
        );
    }
}

#[test]
fn properties_required_and_additional_properties() {
    let schema = compile(json!({
        "type": "object",
        "required": ["project"],
        "properties": { "project": { "type": "string" }, "n": { "type": "integer" } },
        "additionalProperties": false
    }));
    assert!(failures(&schema, json!({ "project": "p", "n": 1 })).is_empty());
    assert_eq!(
        failures(&schema, json!({ "n": "one", "extra": true })),
        [
            "/project: required property is missing",
            "/extra: property is not allowed",
            "/n: expected integer, found string",
        ]
    );

    let open = compile(json!({ "type": "object", "properties": {} }));
    assert!(failures(&open, json!({ "anything": 1 })).is_empty());

    let typed = compile(json!({ "additionalProperties": { "type": "string" } }));
    assert!(failures(&typed, json!({ "a": "x" })).is_empty());
    assert_eq!(
        failures(&typed, json!({ "a": 1 })),
        ["/a: expected string, found number"]
    );
}

#[test]
fn items_point_at_each_element() {
    let schema = compile(json!({
        "type": "object",
        "properties": { "tags": { "type": "array", "items": { "type": "string" } } }
    }));
    assert_eq!(
        failures(&schema, json!({ "tags": ["a", 3, "c", null] })),
        [
            "/tags/1: expected string, found number",
            "/tags/3: expected string, found null",
        ]
    );
}

#[test]
fn pointer_tokens_are_escaped() {
    let schema = compile(json!({ "properties": { "a/b~c": { "type": "string" } } }));
    assert_eq!(
        failures(&schema, json!({ "a/b~c": 1 })),
        ["/a~1b~0c: expected string, found number"]
    );
}

#[test]
fn enum_and_const() {
    let status = compile(json!({ "enum": ["open", "done"] }));
    assert!(failures(&status, json!("open")).is_empty());
    assert_eq!(
        failures(&status, json!("closed")),
        ["(root): expected one of \"open\", \"done\", found \"closed\""]
    );
    let constant = compile(json!({ "const": 7 }));
    assert!(failures(&constant, json!(7)).is_empty());
    assert_eq!(
        failures(&constant, json!(8)),
        ["(root): expected 7, found 8"]
    );
}

#[test]
fn min_length_min_items_minimum_maximum() {
    let name = compile(json!({ "type": "string", "minLength": 2 }));
    assert!(failures(&name, json!("ab")).is_empty());
    assert!(failures(&name, json!("é")).len() == 1);

    let list = compile(json!({ "type": "array", "minItems": 1 }));
    assert!(failures(&list, json!([1])).is_empty());
    assert_eq!(
        failures(&list, json!([])),
        ["(root): expected at least 1 item(s), found 0"]
    );

    let bounded = compile(json!({ "type": "number", "minimum": 1, "maximum": 3 }));
    assert!(failures(&bounded, json!(1)).is_empty());
    assert!(failures(&bounded, json!(3)).is_empty());
    assert_eq!(
        failures(&bounded, json!(0)),
        ["(root): expected at least 1, found 0"]
    );
    assert_eq!(
        failures(&bounded, json!(4)),
        ["(root): expected at most 3, found 4"]
    );
}

#[test]
fn annotations_are_accepted_and_ignored() {
    let schema = compile(json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$comment": "c",
        "title": "t",
        "description": "d",
        "default": 1,
        "examples": [1],
        "type": "integer"
    }));
    assert!(failures(&schema, json!(5)).is_empty());
}

#[test]
fn an_unsupported_keyword_is_refused_where_it_sits() {
    let err = Schema::compile(&json!({
        "type": "object",
        "properties": { "name": { "type": "string", "pattern": "^a" } }
    }))
    .unwrap_err();
    assert_eq!(
        err,
        SchemaError::UnsupportedKeyword {
            pointer: "/properties/name".to_string(),
            keyword: "pattern".to_string(),
        }
    );
}

#[test]
fn a_malformed_keyword_value_is_refused() {
    for schema in [
        json!({ "type": "text" }),
        json!({ "required": "project" }),
        json!({ "minLength": -1 }),
        json!({ "properties": [] }),
        json!({ "enum": "a" }),
    ] {
        assert!(
            matches!(
                Schema::compile(&schema),
                Err(SchemaError::InvalidKeyword { .. })
            ),
            "{schema}"
        );
    }
    assert!(matches!(
        Schema::compile(&json!({ "items": 3 })),
        Err(SchemaError::NotAnObject { .. })
    ));
}

#[test]
fn registration_refuses_an_operation_whose_schema_is_outside_the_subset() {
    let kinds = support::kinds();
    let extension = ScriptedExtension::new("alpha").op_with(
        OperationSpec {
            name: "alpha.run".to_string(),
            summary: "run".to_string(),
            input: json!({ "type": "object", "oneOf": [] }),
            output: json!({}),
            mutates: false,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        },
        |_, _| Ok(json!(null)),
    );
    let host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    assert!(host.extensions().iter().all(|m| m.name != "alpha"));
    assert!(host.operation("alpha.run").is_none());
    let refusal = &host.refusals()[0];
    assert_eq!(refusal.extension, "alpha");
    assert_eq!(
        refusal.reason,
        RefusalReason::InvalidSchema {
            op: "alpha.run".to_string(),
            error: SchemaError::UnsupportedKeyword {
                pointer: String::new(),
                keyword: "oneOf".to_string(),
            },
        }
    );
}
