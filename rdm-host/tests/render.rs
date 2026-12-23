//! An operation may render its own output in the formats its spec
//! declares: the host asks the extension only for a declared format, and
//! reports its failure as the extension's.

mod support;

use std::collections::BTreeMap;

use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    AdapterHints, Error, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, Manifest,
    OperationSpec, RenderFormat,
};
use serde_json::{Value, json};
use support::ScriptedExtension;

/// An extension `acme` whose `acme.show` renders human and markdown, the
/// markdown failing.
fn acme() -> ScriptedExtension {
    ScriptedExtension::new("acme")
        .op("acme.show", false, |_, _| Ok(json!({ "id": "a" })))
        .renders(
            "acme.show",
            &[RenderFormat::Human, RenderFormat::Markdown],
            |request| match request.format {
                RenderFormat::Human => Ok(format!("Show {}\n", request.output["id"])),
                _ => Err(ExtensionError::new(
                    "acme.no-markdown",
                    "acme cannot render markdown today",
                    ErrorClass::Internal,
                )),
            },
        )
}

#[test]
fn a_declared_format_is_rendered_by_the_extension() {
    let kinds = support::kinds();
    let extension = acme();
    let calls = extension.calls();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    let text = host
        .render("acme.show", RenderFormat::Human, &json!({ "id": "a" }))
        .unwrap();
    assert_eq!(text.as_deref(), Some("Show \"a\"\n"));
    assert_eq!(*calls.lock().unwrap(), ["render acme.show human"]);
}

#[test]
fn an_undeclared_format_is_none_without_asking_the_extension() {
    let kinds = support::kinds();
    let extension = acme();
    let calls = extension.calls();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    assert_eq!(
        host.render("acme.show", RenderFormat::Table, &json!({ "id": "a" }))
            .unwrap(),
        None
    );
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn the_extensions_failure_is_its_error() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(acme().boxed())
        .build();
    let err = host
        .render("acme.show", RenderFormat::Markdown, &json!({ "id": "a" }))
        .unwrap_err();
    match err {
        Error::Extension {
            extension,
            op,
            error,
        } => {
            assert_eq!(extension, "acme");
            assert_eq!(op, "acme.show");
            assert_eq!(error.code, "acme.no-markdown");
        }
        other => panic!("expected the extension's error, got {other:?}"),
    }
    // A failed rendering leaves the extension available.
    assert!(
        host.render("acme.show", RenderFormat::Human, &json!({ "id": "a" }))
            .unwrap()
            .is_some()
    );
}

/// An extension that declares a rendering and does not implement
/// `Extension::render`.
struct Unrendering;

impl Extension for Unrendering {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(Manifest {
            name: "plain".to_string(),
            version: Version::new(1, 0, 0),
            api: VersionReq::parse("^0.1.1").unwrap(),
            requires: BTreeMap::new(),
            operations: vec![OperationSpec {
                name: "plain.show".to_string(),
                summary: "show".to_string(),
                input: json!({ "type": "object" }),
                output: json!({}),
                mutates: false,
                hints: AdapterHints::default(),
                renders: vec![RenderFormat::Human],
                view: false,
            }],
            subscriptions: Vec::new(),
            routes: Vec::new(),
            assets: Vec::new(),
            slots: Vec::new(),
            fields: Vec::new(),
        })
    }

    fn call(&mut self, _: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Ok(json!({}))
    }
}

#[test]
fn the_default_render_is_not_handled() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(Unrendering))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let err = host
        .render("plain.show", RenderFormat::Human, &json!({}))
        .unwrap_err();
    match err {
        Error::Extension { error, .. } => {
            assert_eq!(error.code, "host.render-not-handled");
            assert!(error.message.contains("Extension::render"), "{error}");
        }
        other => panic!("expected the extension's error, got {other:?}"),
    }
}

#[test]
fn an_unknown_operation_is_unknown() {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds).build();
    let err = host
        .render("acme.show", RenderFormat::Human, &json!({}))
        .unwrap_err();
    assert!(
        matches!(err, Error::UnknownOperation { ref op } if op == "acme.show"),
        "{err}"
    );
}
