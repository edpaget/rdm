//! A plan repo in memory and the operations of the extensions a review
//! reads through, called as an adapter calls them: one top-level call per
//! operation, each committed.

#![allow(dead_code)]

use rdm_host::{CallContext, ExtensionHost, Ports};
use rdm_kernel::store::{MemoryStore, Store};
use serde_json::{Value, json};

/// The project every test works in.
pub const PROJECT: &str = "demo";

/// A host with the reviews extension and the extensions it reads plan
/// items through.
pub fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
        .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// A committed plan repo with project [`PROJECT`].
pub struct Repo {
    /// The store.
    pub store: MemoryStore,
}

impl Repo {
    /// An empty project.
    pub fn new() -> Repo {
        let mut store = MemoryStore::new();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
        store.commit().unwrap();
        Repo { store }
    }

    /// `op` on `input` (with `project` set) as one top-level call by actor
    /// `ed`, committed when it succeeds.
    pub fn try_call(
        &mut self,
        op: &str,
        mut input: Value,
    ) -> Result<Value, rdm_host::ExtensionError> {
        input["project"] = json!(PROJECT);
        let context = CallContext::new(Some("ed".to_string()));
        let output = host()
            .call(Ports::new(&mut self.store, &context), op, input)
            .map_err(rdm_host::ExtensionError::from)?
            .output;
        self.store.commit().unwrap();
        Ok(output)
    }

    /// [`Repo::try_call`], which must succeed.
    pub fn call(&mut self, op: &str, input: Value) -> Value {
        self.try_call(op, input)
            .unwrap_or_else(|err| panic!("{op}: {err}"))
    }

    /// Creates task `slug` with `body`.
    pub fn task(&mut self, slug: &str, body: &str) {
        self.call(
            "task.create",
            json!({ "slug": slug, "title": slug, "body": body }),
        );
    }

    /// Starts a review of `on`, returning its id.
    pub fn start(&mut self, on: &str) -> String {
        let review = self.call("review.start", json!({ "on": on }));
        review["id"].as_str().unwrap().to_string()
    }

    /// The review `id`, as `review.show` reports it.
    pub fn show(&mut self, id: &str) -> Value {
        self.call("review.show", json!({ "review_id": id }))
    }
}
