//! Fixtures shared by the host's integration tests: an extension whose
//! operations run closures, a store that counts its flushes, and a kind
//! registry with one `widget` kind.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rdm_host::{AdapterHints, Extension, ExtensionError, Host, Manifest, OperationSpec};
use rdm_kernel::kind::{DocRef, KindRegistry, KindSpec, Layout, Roles};
use rdm_kernel::store::{DirEntry, RelPath, Revision};
use rdm_kernel::{Doc, Store, VersionedStore};
use semver::{Version, VersionReq};
use serde_json::{Value, json};

/// What a scripted operation runs.
pub type Handler =
    Box<dyn FnMut(Value, &mut dyn Host) -> Result<Value, ExtensionError> + Send + 'static>;

/// An extension whose operations run closures over `&mut dyn Host`, and
/// that records every call it receives.
pub struct ScriptedExtension {
    manifest: Manifest,
    handlers: BTreeMap<String, Handler>,
    calls: Arc<Mutex<Vec<String>>>,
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
            },
            handlers: BTreeMap::new(),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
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

    /// The calls this extension received, by operation name, shared.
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
}

/// A store that counts its commits and records the paths each one flushed.
pub struct CountingStore<S> {
    pub inner: S,
    pub commits: usize,
    pub flushes: Vec<Vec<String>>,
    pub discards: usize,
    pending: Vec<String>,
}

impl<S> CountingStore<S> {
    pub fn new(inner: S) -> Self {
        CountingStore {
            inner,
            commits: 0,
            flushes: Vec::new(),
            discards: 0,
            pending: Vec::new(),
        }
    }
}

impl<S: Store> Store for CountingStore<S> {
    fn read(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.inner.read(path)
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

/// An extension error for a test to fail with.
pub fn failure(message: &str) -> ExtensionError {
    ExtensionError::new("test.failure", message, rdm_host::ErrorClass::Internal)
}
