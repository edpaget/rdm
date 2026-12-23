//! Fixtures shared by the host's integration tests: an extension whose
//! operations and event handler run closures, a store that counts its
//! flushes, kind registries with a `widget` kind (and a `gadget` kind), and
//! a call context.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use rdm_host::{
    AdapterHints, CallContext, Event, EventDetail, EventName, Extension, ExtensionError, Host,
    Manifest, OperationSpec, RenderFormat, RenderRequest, Subscription, Verdict,
};
use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
use rdm_kernel::store::{DirEntry, RelPath, Revision, Stamp};
use rdm_kernel::{Doc, Store, VersionedStore};
use semver::{Version, VersionReq};
use serde_json::{Value, json};

/// What a scripted operation runs.
pub type Handler =
    Box<dyn FnMut(Value, &mut dyn Host) -> Result<Value, ExtensionError> + Send + 'static>;

/// What a scripted event handler runs.
pub type EventHandler =
    Box<dyn FnMut(&Event, &mut dyn Host) -> Result<Verdict, ExtensionError> + Send + 'static>;

/// What a scripted render hook runs.
pub type RenderHandler =
    Box<dyn FnMut(&RenderRequest<'_>) -> Result<String, ExtensionError> + Send + 'static>;

/// An extension whose operations, render hooks and event handler run
/// closures over `&mut dyn Host`, and that records every call, render and
/// event it receives. Without an event handler it accepts every event.
pub struct ScriptedExtension {
    manifest: Manifest,
    kinds: Vec<KindSpec>,
    handlers: BTreeMap<String, Handler>,
    renderers: BTreeMap<String, RenderHandler>,
    on_event: Option<EventHandler>,
    calls: Arc<Mutex<Vec<String>>>,
    events: Arc<Mutex<Vec<Event>>>,
}

impl ScriptedExtension {
    /// An extension `name` at version 1.0.0, for host API `^0.1`, with no
    /// operations.
    pub fn new(name: &str) -> Self {
        ScriptedExtension {
            manifest: Manifest {
                name: name.to_string(),
                version: Version::new(1, 0, 0),
                api: VersionReq::parse("^0.1").unwrap(),
                requires: BTreeMap::new(),
                operations: Vec::new(),
                subscriptions: Vec::new(),
                routes: Vec::new(),
                assets: Vec::new(),
                slots: Vec::new(),
                fields: Vec::new(),
            },
            kinds: Vec::new(),
            handlers: BTreeMap::new(),
            renderers: BTreeMap::new(),
            on_event: None,
            calls: Arc::new(Mutex::new(Vec::new())),
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Declares the kind `spec`, after any declared before it.
    pub fn kind(mut self, spec: KindSpec) -> Self {
        self.kinds.push(spec);
        self
    }

    /// Declares `route`, served by one of its operations.
    pub fn route(mut self, route: rdm_host::RouteSpec) -> Self {
        self.manifest.routes.push(route);
        self
    }

    /// Declares `asset`.
    pub fn asset(mut self, asset: rdm_host::AssetSpec) -> Self {
        self.manifest.assets.push(asset);
        self
    }

    /// Fills the UI slot `slot` with its operation `op`.
    pub fn slot(mut self, slot: &str, op: &str) -> Self {
        self.manifest.slots.push(rdm_host::SlotSpec::new(slot, op));
        self
    }

    /// Contributes the frontmatter field `spec`.
    pub fn field(mut self, spec: rdm_host::FieldSpec) -> Self {
        self.manifest.fields.push(spec);
        self
    }

    /// Subscribes to `event` for the documents of `kinds`.
    pub fn subscribe(mut self, event: EventName, kinds: &[&str], detail: EventDetail) -> Self {
        self.manifest.subscriptions.push(Subscription {
            event,
            kinds: kinds.iter().map(ToString::to_string).collect(),
            detail,
        });
        self
    }

    /// Handles every event with `handler`.
    pub fn on_event(
        mut self,
        handler: impl FnMut(&Event, &mut dyn Host) -> Result<Verdict, ExtensionError> + Send + 'static,
    ) -> Self {
        self.on_event = Some(Box::new(handler));
        self
    }

    /// The events this extension was delivered, shared.
    pub fn events(&self) -> Arc<Mutex<Vec<Event>>> {
        Arc::clone(&self.events)
    }

    pub fn version(mut self, version: &str) -> Self {
        self.manifest.version = Version::parse(version).unwrap();
        self
    }

    pub fn api(mut self, range: &str) -> Self {
        self.manifest.api = VersionReq::parse(range).unwrap();
        self
    }

    pub fn requires(mut self, name: &str, range: &str) -> Self {
        self.manifest
            .requires
            .insert(name.to_string(), VersionReq::parse(range).unwrap());
        self
    }

    /// Adds operation `name` taking any object and returning anything.
    pub fn op(
        self,
        name: &str,
        mutates: bool,
        handler: impl FnMut(Value, &mut dyn Host) -> Result<Value, ExtensionError> + Send + 'static,
    ) -> Self {
        self.op_with(
            OperationSpec {
                name: name.to_string(),
                summary: format!("scripted {name}"),
                input: json!({ "type": "object" }),
                output: json!({}),
                mutates,
                hints: AdapterHints::default(),
                renders: Vec::new(),
                view: false,
            },
            handler,
        )
    }

    /// Adds operation `spec`.
    pub fn op_with(
        mut self,
        spec: OperationSpec,
        handler: impl FnMut(Value, &mut dyn Host) -> Result<Value, ExtensionError> + Send + 'static,
    ) -> Self {
        self.handlers.insert(spec.name.clone(), Box::new(handler));
        self.manifest.operations.push(spec);
        self
    }

    /// Declares that operation `op`, already added, renders its output in
    /// `formats`, rendered by `handler`.
    pub fn renders(
        mut self,
        op: &str,
        formats: &[RenderFormat],
        handler: impl FnMut(&RenderRequest<'_>) -> Result<String, ExtensionError> + Send + 'static,
    ) -> Self {
        let spec = self
            .manifest
            .operations
            .iter_mut()
            .find(|spec| spec.name == op)
            .expect("a scripted operation");
        spec.renders = formats.to_vec();
        self.renderers.insert(op.to_string(), Box::new(handler));
        self
    }

    /// The calls this extension received, by operation name — a render as
    /// `render <op> <format>` — shared.
    pub fn calls(&self) -> Arc<Mutex<Vec<String>>> {
        Arc::clone(&self.calls)
    }

    pub fn boxed(self) -> Box<dyn Extension> {
        Box::new(self)
    }
}

impl Extension for ScriptedExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(self.manifest.clone())
    }

    fn kinds(&self) -> Vec<KindSpec> {
        self.kinds.clone()
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.calls.lock().unwrap().push(op.to_string());
        let handler = self.handlers.get_mut(op).expect("a scripted operation");
        handler(input, host)
    }

    fn render(&mut self, request: &RenderRequest<'_>) -> Result<String, ExtensionError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("render {} {}", request.op, request.format));
        let handler = self
            .renderers
            .get_mut(request.op)
            .expect("a scripted render hook");
        handler(request)
    }

    fn event(&mut self, event: &Event, host: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        self.events.lock().unwrap().push(event.clone());
        match &mut self.on_event {
            Some(handler) => handler(event, host),
            None => Ok(Verdict::Accept),
        }
    }
}

/// A store that counts its commits and records the paths each one flushed,
/// and counts the documents read. A stamp is not a read of the caller's.
pub struct CountingStore<S> {
    pub inner: S,
    reads: AtomicUsize,
    pub commits: usize,
    pub flushes: Vec<Vec<String>>,
    pub discards: usize,
    pending: Vec<String>,
}

impl<S> CountingStore<S> {
    pub fn new(inner: S) -> Self {
        CountingStore {
            inner,
            reads: AtomicUsize::new(0),
            commits: 0,
            flushes: Vec::new(),
            discards: 0,
            pending: Vec::new(),
        }
    }

    /// How many times a document was read.
    pub fn reads(&self) -> usize {
        self.reads.load(Ordering::Relaxed)
    }
}

impl<S: Store> Store for CountingStore<S> {
    fn read(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.read(path)
    }

    fn stamp(&self, path: &RelPath) -> rdm_kernel::Result<Option<Stamp>> {
        self.inner.stamp(path)
    }

    fn exists(&self, path: &RelPath) -> bool {
        self.inner.exists(path)
    }

    fn list(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.inner.list(path)
    }

    fn write(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.inner.write(path, content)?;
        self.pending.push(path.as_str().to_string());
        Ok(())
    }

    fn delete(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.inner.delete(path)?;
        self.pending.push(path.as_str().to_string());
        Ok(())
    }

    fn commit(&mut self) -> rdm_kernel::Result<()> {
        self.inner.commit()?;
        self.commits += 1;
        let mut flushed = std::mem::take(&mut self.pending);
        flushed.sort();
        flushed.dedup();
        self.flushes.push(flushed);
        Ok(())
    }

    fn discard(&mut self) {
        self.inner.discard();
        self.discards += 1;
        self.pending.clear();
    }
}

impl<S: VersionedStore> VersionedStore for CountingStore<S> {
    fn head_sha(&self) -> rdm_kernel::Result<String> {
        self.inner.head_sha()
    }

    fn fetch_body_at(&self, path: &RelPath, sha: &str) -> rdm_kernel::Result<String> {
        self.inner.fetch_body_at(path, sha)
    }

    fn revisions_of(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>> {
        self.inner.revisions_of(path)
    }

    fn resolve_revision(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.inner.resolve_revision(rev)
    }
}

/// The call context the tests call with: actor `tester`, and the entry
/// `test.flag` set to `"on"`.
pub fn context() -> &'static CallContext {
    static CONTEXT: LazyLock<CallContext> = LazyLock::new(|| {
        CallContext::new(Some("tester".to_string()))
            .with_entry("test.flag", json!("on"))
            .unwrap()
    });
    &CONTEXT
}

/// [`kinds`] plus a second kind, `gadget`, at
/// `projects/{project}/gadgets/{gadget}.md`.
pub fn kinds_two() -> KindRegistry {
    let mut registry = kinds();
    registry
        .register(KindSpec {
            name: "gadget",
            id: "{gadget}",
            layouts: &[Layout {
                name: "active",
                template: "projects/{project}/gadgets/{gadget}.md",
            }],
            aliases: &[],
            roles: Roles::default(),
            references: &[],
            view_check: None,
            hooks: KindHooks::default(),
            parts: None,
        })
        .unwrap();
    registry
}

/// Gadget `id`.
pub fn gadget(id: &str) -> DocRef {
    DocRef::new("gadget", id)
}

/// A registry with one kind, `widget`: active at
/// `projects/{project}/widgets/{widget}.md`, archived at
/// `projects/{project}/archive/widgets/{widget}.md`.
pub fn kinds() -> KindRegistry {
    let mut registry = KindRegistry::new();
    registry
        .register(KindSpec {
            name: "widget",
            id: "{widget}",
            layouts: &[
                Layout {
                    name: "active",
                    template: "projects/{project}/widgets/{widget}.md",
                },
                Layout {
                    name: "archive",
                    template: "projects/{project}/archive/widgets/{widget}.md",
                },
            ],
            aliases: &[],
            roles: Roles::default(),
            references: &[],
            view_check: None,
            hooks: KindHooks::default(),
            parts: None,
        })
        .unwrap();
    registry
}

/// Widget `id` of project `p`.
pub fn widget(id: &str) -> DocRef {
    DocRef::new("widget", id)
}

/// The active path of widget `id` of project `p`.
pub fn widget_path(id: &str) -> RelPath {
    RelPath::new(&format!("projects/p/widgets/{id}.md")).unwrap()
}

/// A widget document titled `title`.
pub fn widget_doc(title: &str) -> Doc {
    Doc::parse(&format!("---\ntitle: {title}\n---\n")).unwrap()
}

/// Asserts nothing is staged in `store`'s memory store: committing it
/// flushes nothing, so its head does not move.
pub fn assert_nothing_staged(store: &mut CountingStore<rdm_kernel::store::MemoryStore>) {
    let head = store.inner.head_sha().unwrap();
    store.inner.commit().unwrap();
    assert_eq!(
        store.inner.head_sha().unwrap(),
        head,
        "something was staged"
    );
}

/// A refusal with one reason, `message`.
pub fn refuse(message: &str) -> Verdict {
    Verdict::Refuse(vec![rdm_host::Reason {
        doc: None,
        message: message.to_string(),
    }])
}

/// An extension error for a test to fail with.
pub fn failure(message: &str) -> ExtensionError {
    ExtensionError::new("test.failure", message, rdm_host::ErrorClass::Internal)
}
