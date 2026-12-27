//! What the handler that keeps reviewed commits says when it cannot read the
//! review. How it keeps them is tested with the binary.

mod support;

use rdm_extkit::Kit;
use rdm_host::{
    AdapterHints, Error, Extension, ExtensionError, ExtensionHost, Host, Manifest, OperationSpec,
    Ports,
};
use rdm_kernel::doc::Doc;
use rdm_kernel::kind::DocRef;
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};
use support::{context, kinds};

const KIT: Kit = Kit::new("submitter");

/// Submits the review `r1`, whose target no build of rdm can read.
struct Submitter;

impl Extension for Submitter {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let submit = OperationSpec {
            name: "submitter.submit".to_string(),
            summary: "Submit".to_string(),
            input: json!({ "type": "object" }),
            output: json!({ "type": "object" }),
            mutates: true,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        };
        KIT.manifest("0.1.0", vec![submit])
    }

    fn call(&mut self, _: &str, _: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let review = "---\nsubmitted: 2026-01-02T03:04:05Z\ntarget:\n  kind: other\n---\n";
        let review = Doc::parse(review).unwrap();
        host.put("proj", &DocRef::new("review", "r1"), &review)?;
        Ok(json!({}))
    }
}

#[test]
fn a_review_that_cannot_be_read_is_named_with_the_command_that_keeps_it() {
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(rdm_ext_worktrees::WorktreesExtension::new()))
        .extension(Box::new(Submitter))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let mut store = MemoryStore::new();
    let context = context();
    let ports = Ports::new(&mut store, &context);
    let done: Result<_, Error> = host.call(ports, "submitter.submit", json!({}));
    let reports = format!("{:?}", done.unwrap().reports);
    for part in [
        "the commits of review r1 are not kept",
        "git update-ref refs/rdm/reviews/r1",
    ] {
        assert!(reports.contains(part), "{reports}");
    }
}
