//! What [`Kit::with_contributed`] adds to an operation's output, and which
//! outputs it refuses.

use std::collections::BTreeMap;

use rdm_extkit::Kit;
use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    CallContext, Error, ErrorClass, Extension, ExtensionError, ExtensionHost, FieldSpec, Host,
    Manifest, OperationSpec, Ports,
};
use rdm_kernel::KindRegistry;
use rdm_kernel::kind::{DocRef, KindHooks, KindSpec, Layout, Roles};
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use serde_json::{Value, json};

const KIT: Kit = Kit::new("acme");

/// `acme`, contributing its fields to widgets. `acme.show` returns its input
/// as what it shows of widget `w` of project `p`.
struct Acme(Vec<FieldSpec>);

impl Extension for Acme {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(Manifest {
            name: "acme".to_string(),
            version: Version::new(1, 0, 0),
            api: VersionReq::parse("^0.1").unwrap(),
            requires: BTreeMap::new(),
            operations: vec![OperationSpec {
                name: "acme.show".to_string(),
                summary: "Show a widget".to_string(),
                input: json!({}),
                output: json!({}),
                mutates: false,
                hints: Default::default(),
                renders: Vec::new(),
                view: false,
            }],
            subscriptions: Vec::new(),
            routes: Vec::new(),
            assets: Vec::new(),
            slots: Vec::new(),
            fields: self.0.clone(),
        })
    }

    fn call(
        &mut self,
        _: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        KIT.with_contributed(host, "p", &DocRef::new("widget", "w"), input)
    }
}

/// What `acme.show` answers when the widget it shows has `acme_weight: 3`
/// and `acme` contributes `fields`.
fn shown(fields: Vec<FieldSpec>, output: Value) -> Result<Value, Error> {
    let mut kinds = KindRegistry::new();
    kinds
        .register(KindSpec {
            name: "widget",
            id: "{widget}",
            layouts: &[Layout {
                name: "active",
                template: "projects/{project}/widgets/{widget}.md",
            }],
            aliases: &[],
            roles: Roles::default(),
            references: &[],
            view_check: None,
            hooks: KindHooks::default(),
            parts: None,
        })
        .unwrap();
    let mut store = MemoryStore::new();
    let path = RelPath::new("projects/p/widgets/w.md").unwrap();
    let widget = "---\ntitle: W\nacme_weight: 3\n---\n".to_string();
    store.write(&path, widget).unwrap();
    store.commit().unwrap();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(Acme(fields)))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let context = CallContext::new(None);
    host.call(Ports::new(&mut store, &context), "acme.show", output)
        .map(|outcome| outcome.output)
}

fn weight() -> Vec<FieldSpec> {
    vec![FieldSpec {
        kind: "widget".to_string(),
        field: "acme_weight".to_string(),
        schema: json!({ "type": "integer" }),
        reference: None,
    }]
}

#[test]
fn an_object_gains_the_fields_its_document_has() {
    let output = json!({ "slug": "w" });
    assert_eq!(shown(Vec::new(), output.clone()).unwrap(), output);
    assert_eq!(
        shown(weight(), output).unwrap(),
        json!({
            "slug": "w",
            "contributed": [{ "extension": "acme", "field": "acme_weight", "value": 3 }],
        })
    );
}

#[test]
fn an_output_that_is_no_object_is_refused_whatever_the_document_has() {
    for fields in [Vec::new(), weight()] {
        for output in [
            json!([{ "slug": "w" }]),
            json!("w"),
            json!(true),
            json!(null),
        ] {
            let err = ExtensionError::from(shown(fields.clone(), output.clone()).unwrap_err());
            assert_eq!(err.class, ErrorClass::Internal, "{output}: {err}");
            assert_eq!(err.code, "acme.output-not-an-object", "{output}: {err}");
            assert!(err.message.contains("widget/w"), "{output}: {err}");
        }
    }
}
