//! The dispatcher: [`ExtensionHost::call`] runs one top-level operation as
//! one changeset, through a call scope that implements [`Host`] for the
//! extension it calls.

use std::collections::BTreeMap;

use rdm_kernel::edge::{Edge, EdgeTable};
use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::query::{self, DocQuery, ListedDoc};
use rdm_kernel::source::{SourceEntry, SourceRepo};
use rdm_kernel::store::{DirEntry, RelPath, Revision};
use rdm_kernel::tags::{self, TagUse};
use rdm_kernel::{Doc, VersionedStore};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::extension::{Extension, ExtensionError};
use crate::host_api::{EdgeQuery, Host};
use crate::manifest::Manifest;
use crate::registry::{ExtensionHost, OpEntry};

/// What a top-level call runs against: the store its writes are staged in,
/// and the source repository, when the caller has one.
pub struct Ports<'a, S> {
    /// The store. Nothing may be staged in it when the call begins.
    pub store: &'a mut S,
    /// The source repository the source-port methods read, if any.
    pub source: Option<&'a dyn SourceRepo>,
}

impl ExtensionHost<'_> {
    /// Runs operation `op` on `input` as one top-level call: one changeset.
    ///
    /// The input is validated against the operation's input schema before
    /// the extension runs, and its output against its output schema after.
    /// Every write any extension makes during the call, nested calls
    /// included, is staged in `ports.store`. When the call succeeds and the
    /// operation is mutating, the store is committed — flushed — exactly
    /// once; a read-only operation is never committed. When it fails in any
    /// way, the store is discarded and the error returned.
    ///
    /// A read-only operation (top-level or nested) that staged a write
    /// fails with [`Error::ReadOnlyOperationWrote`]. A nested call that
    /// fails after its subtree staged a write fails the whole call with
    /// [`Error::NestedCallFailed`], even when its caller handled the
    /// failure, because the store has no savepoints; a nested call refused
    /// before it runs (unknown operation, invalid input, re-entry) stages
    /// nothing and does not.
    ///
    /// # Preconditions
    ///
    /// Nothing is staged in `ports.store` when the call begins: the call
    /// commits or discards everything staged in it.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownOperation`], [`Error::InvalidInput`],
    /// [`Error::InvalidOutput`], [`Error::ReadOnlyOperationWrote`],
    /// [`Error::NestedCallFailed`], [`Error::Extension`] for the
    /// operation's own failure, or [`Error::Kernel`] when the commit fails.
    pub fn call<S: VersionedStore>(
        &mut self,
        ports: Ports<'_, S>,
        op: &str,
        input: Value,
    ) -> Result<Value> {
        let Ports { store, source } = ports;
        let mut state = CallState::default();
        let ExtensionHost {
            kinds,
            manifests,
            slots,
            ops,
            ..
        } = self;
        let (result, _) = CallScope {
            kinds,
            manifests: manifests.as_slice(),
            ops: &*ops,
            slots: slots.as_mut_slice(),
            state: &mut state,
            store: &mut *store,
            source,
        }
        .invoke(op, input);
        let result = match (result, state.poison.take()) {
            (Ok(_), Some((nested, source))) => Err(Error::NestedCallFailed {
                op: op.to_string(),
                nested,
                source,
            }),
            (result, _) => result,
        };
        match result {
            Ok(value) => {
                if ops.get(op).is_some_and(|entry| entry.mutates)
                    && let Err(err) = store.commit()
                {
                    store.discard();
                    return Err(Error::Kernel(err));
                }
                Ok(value)
            }
            Err(err) => {
                store.discard();
                Err(err)
            }
        }
    }
}

/// What one top-level call tracks across its nested calls.
#[derive(Default)]
struct CallState {
    /// The extensions on the call stack, outermost first.
    stack: Vec<String>,
    /// Every path written or deleted, in order.
    writes: Vec<String>,
    /// The first nested call that failed after its subtree wrote.
    poison: Option<(String, ExtensionError)>,
}

/// The [`Host`] an extension is handed while one of its operations runs.
struct CallScope<'a, S> {
    kinds: &'a KindRegistry,
    manifests: &'a [Manifest],
    ops: &'a BTreeMap<String, OpEntry>,
    slots: &'a mut [Option<Box<dyn Extension>>],
    state: &'a mut CallState,
    store: &'a mut S,
    source: Option<&'a dyn SourceRepo>,
}

impl<'a, S: VersionedStore> CallScope<'a, S> {
    /// Looks up, validates and runs `op`, and reports whether its subtree
    /// staged a write.
    fn invoke(&mut self, op: &str, input: Value) -> (Result<Value>, bool) {
        let ops: &'a BTreeMap<String, OpEntry> = self.ops;
        let Some(entry) = ops.get(op) else {
            return (Err(Error::UnknownOperation { op: op.to_string() }), false);
        };
        let violations = entry.input.validate(&input);
        if !violations.is_empty() {
            return (
                Err(Error::InvalidInput {
                    op: op.to_string(),
                    violations,
                }),
                false,
            );
        }
        let index = entry.extension;
        let name = self.manifests[index].name.clone();
        let Some(mut extension) = self.slots[index].take() else {
            return (
                Err(Error::Reentrant {
                    op: op.to_string(),
                    extension: name,
                    stack: self.state.stack.clone(),
                }),
                false,
            );
        };
        self.state.stack.push(name.clone());
        let start = self.state.writes.len();
        let result = {
            let mut inner = CallScope {
                kinds: self.kinds,
                manifests: self.manifests,
                ops: self.ops,
                slots: &mut *self.slots,
                state: &mut *self.state,
                store: &mut *self.store,
                source: self.source,
            };
            extension.call(op, input, &mut inner)
        };
        self.state.stack.pop();
        self.slots[index] = Some(extension);
        let written = &self.state.writes[start..];
        let wrote = !written.is_empty();
        let result = match result {
            Err(error) => Err(Error::Extension {
                extension: name,
                op: op.to_string(),
                error,
            }),
            Ok(value) => {
                let violations = entry.output.validate(&value);
                if !violations.is_empty() {
                    Err(Error::InvalidOutput {
                        op: op.to_string(),
                        violations,
                    })
                } else if !entry.mutates && wrote {
                    let mut paths = written.to_vec();
                    paths.sort();
                    paths.dedup();
                    Err(Error::ReadOnlyOperationWrote {
                        op: op.to_string(),
                        paths,
                    })
                } else {
                    Ok(value)
                }
            }
        };
        (result, wrote)
    }

    /// Where document `doc` of project `project` lives in each of its
    /// kind's layouts, in declaration order.
    fn layouts(&self, project: &str, doc: &DocRef) -> Result<Vec<(&'static str, RelPath)>> {
        let invalid = || Error::InvalidDocRef { doc: doc.label() };
        let kind = self.kinds.kind(doc.kind()).ok_or_else(invalid)?;
        let bindings = self.kinds.id_bindings(doc).ok_or_else(invalid)?;
        let mut pairs: Vec<(&str, &str)> = vec![("project", project)];
        pairs.extend(bindings.iter().map(|(var, value)| (*var, value.as_str())));
        kind.layouts()
            .iter()
            .map(|layout| {
                self.kinds
                    .path(kind.name(), layout.name, &pairs)
                    .map(|path| (layout.name, path))
                    .ok_or_else(invalid)
            })
            .collect()
    }

    /// The path document `doc` is stored at now, if it exists.
    fn located(&self, project: &str, doc: &DocRef) -> Result<Option<RelPath>> {
        Ok(self
            .layouts(project, doc)?
            .into_iter()
            .map(|(_, path)| path)
            .find(|path| self.store.exists(path)))
    }

    /// Stages a write and records it.
    fn stage_write(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.store.write(path, content)?;
        self.state.writes.push(path.as_str().to_string());
        Ok(())
    }

    /// Stages a deletion and records it.
    fn stage_delete(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.store.delete(path)?;
        self.state.writes.push(path.as_str().to_string());
        Ok(())
    }

    fn source(&self) -> Result<&'a dyn SourceRepo> {
        self.source.ok_or(Error::NoSourceRepo)
    }
}

/// `err` naming document `path`, when it is a frontmatter error.
fn in_document(path: &RelPath) -> impl Fn(rdm_kernel::Error) -> Error + '_ {
    move |err| match err {
        rdm_kernel::Error::FrontmatterParse(problem) => Error::Kernel(
            rdm_kernel::Error::FrontmatterParse(problem.in_document(path.as_str())),
        ),
        other => Error::Kernel(other),
    }
}

impl<S: VersionedStore> Host for CallScope<'_, S> {
    fn kinds(&self) -> &KindRegistry {
        self.kinds
    }

    fn list(&self, query: &DocQuery) -> Result<Vec<ListedDoc>> {
        Ok(query::list(self.kinds, &*self.store, query)?)
    }

    fn get(&self, project: &str, doc: &DocRef, at: Option<&str>) -> Result<Option<Doc>> {
        for (_, path) in self.layouts(project, doc)? {
            let text = match at {
                None if !self.store.exists(&path) => continue,
                None => self.store.read(&path)?,
                Some(rev) => match self.store.fetch_body_at(&path, rev) {
                    Ok(text) => text,
                    Err(rdm_kernel::Error::BodyAtRevisionMissing { .. }) => continue,
                    Err(err) => return Err(Error::Kernel(err)),
                },
            };
            return Doc::parse(&text).map(Some).map_err(in_document(&path));
        }
        Ok(None)
    }

    fn put(&mut self, project: &str, doc: &DocRef, content: &Doc) -> Result<()> {
        let path = match self.located(project, doc)? {
            Some(path) => path,
            None => self.layouts(project, doc)?.swap_remove(0).1,
        };
        let text = content.render().map_err(in_document(&path))?;
        Ok(self.stage_write(&path, text)?)
    }

    fn delete(&mut self, project: &str, doc: &DocRef) -> Result<()> {
        let path = self
            .located(project, doc)?
            .ok_or_else(|| Error::DocumentNotFound { doc: doc.label() })?;
        Ok(self.stage_delete(&path)?)
    }

    fn relocate(&mut self, project: &str, doc: &DocRef, to_layout: &str) -> Result<()> {
        let target = self
            .layouts(project, doc)?
            .into_iter()
            .find(|(layout, _)| *layout == to_layout)
            .map(|(_, path)| path)
            .ok_or_else(|| Error::UnknownLayout {
                kind: doc.kind().to_string(),
                layout: to_layout.to_string(),
            })?;
        let current = self
            .located(project, doc)?
            .ok_or_else(|| Error::DocumentNotFound { doc: doc.label() })?;
        if current == target {
            return Ok(());
        }
        let text = self.store.read(&current)?;
        self.stage_write(&target, text)?;
        Ok(self.stage_delete(&current)?)
    }

    fn edges(&self, project: &str, query: &EdgeQuery) -> Result<Vec<Edge>> {
        let table = EdgeTable::build(self.kinds, &*self.store, project)?;
        Ok(table
            .edges()
            .iter()
            .filter(|edge| query.matches(edge))
            .cloned()
            .collect())
    }

    fn tag_counts(&self, project: &str, kinds: &[String]) -> Result<Vec<TagUse>> {
        let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
        Ok(tags::tag_counts(self.kinds, &*self.store, project, &kinds)?)
    }

    fn source_rev_parse(&self, rev: &str) -> Result<Option<String>> {
        Ok(self.source()?.rev_parse(rev)?)
    }

    fn source_read(&self, rev: &str, path: &str) -> Result<SourceEntry> {
        Ok(self.source()?.read_at(rev, path)?)
    }

    fn source_diff(&self, base: &str, head: &str, path: &str) -> Result<Option<String>> {
        Ok(self.source()?.unified_diff(base, head, path)?)
    }

    fn read_path(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        self.store.read(path)
    }

    fn path_exists(&self, path: &RelPath) -> bool {
        self.store.exists(path)
    }

    fn list_dir(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.store.list(path)
    }

    fn write_path(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.stage_write(path, content)
    }

    fn delete_path(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.stage_delete(path)
    }

    fn head(&self) -> rdm_kernel::Result<String> {
        self.store.head_sha()
    }

    fn read_path_at(&self, path: &RelPath, rev: &str) -> rdm_kernel::Result<String> {
        self.store.fetch_body_at(path, rev)
    }

    fn path_revisions(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>> {
        self.store.revisions_of(path)
    }

    fn call(&mut self, op: &str, input: Value) -> Result<Value> {
        let (result, wrote) = self.invoke(op, input);
        if let Err(err) = &result
            && wrote
            && self.state.poison.is_none()
        {
            self.state.poison = Some((op.to_string(), ExtensionError::from(err)));
        }
        result
    }
}
