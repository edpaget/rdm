//! [`EdgeCache`]: each project's edge table, kept between calls.

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rdm_kernel::edge::{DocumentEdges, Edge, EdgeTable};
use rdm_kernel::kind::{Kind, KindRegistry};
use rdm_kernel::store::{RelPath, Stamp, Store, content_digest};

/// How many documents and edges a cache keeps, over all projects.
const LIMIT: usize = 250_000;

/// The edge tables of a plan repo's projects, kept between the calls of a
/// process that makes many.
///
/// A caller that serves many calls over one plan repo — a server — keeps one
/// and hands it to each call with
/// [`Ports::with_edge_cache`](crate::Ports::with_edge_cache); then
/// [`Host::edges`](crate::Host::edges) reads and parses only what changed
/// since the last call that asked. Without one, every such read reads the
/// whole project.
///
/// **A kept table is never taken on trust.** Every read lists the project's
/// documents and asks the store for each one's [stamp](Store::stamp); a
/// document whose stamp is not the one its edges were read under is read
/// again, and parsed again unless its text is the same. So a document
/// written, added or deleted by this process, another one or an editor is
/// seen by the next read. One that changes *while* a table is read is seen
/// by that read or the next: the stamp kept with it was taken before it was
/// read. What a stamp cannot tell apart the cache cannot either; the
/// filesystem store's says where that is.
///
/// **Nothing uncommitted is in it.** A call that has staged a write reads
/// its edges past the cache, so it sees its own writes and nobody else does.
///
/// A table is kept under its project's name, with the
/// [kinds](KindRegistry::same_declarations) it was read over: a call with
/// other kinds reads the project afresh. The least recently used projects
/// are dropped when more than 250,000 documents and edges are kept. A
/// project without documents is not kept, and a read that fails changes
/// nothing.
///
/// Reads run concurrently: the cache is locked only to take or keep a table,
/// so two that find the same change both read it.
pub struct EdgeCache {
    limit: usize,
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    /// Counts the uses, to tell which project was used last.
    clock: u64,
    projects: HashMap<String, Project>,
}

struct Project {
    used: u64,
    read: Arc<Read>,
}

/// One project as it was read.
struct Read {
    kinds: KindRegistry,
    /// Its documents, in table order.
    documents: Vec<Document>,
    table: Arc<EdgeTable>,
}

/// One document of a [`Read`].
struct Document {
    listed: DocumentEdges,
    /// What the store said of it before it was read.
    stamp: Stamp,
    /// The digest of the text the edges came from.
    digest: String,
    /// Where its edges are in the table.
    edges: Range<usize>,
}

/// Where a document's edges come from when a table is put together.
enum Source {
    /// The table before, there.
    Kept(Range<usize>),
    /// Its text, just now.
    Parsed(Vec<Edge>),
}

impl Default for EdgeCache {
    fn default() -> EdgeCache {
        EdgeCache::new()
    }
}

impl fmt::Debug for EdgeCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EdgeCache")
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl EdgeCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> EdgeCache {
        EdgeCache::with_limit(LIMIT)
    }

    /// An empty cache that keeps at most `limit` documents and edges.
    #[must_use]
    pub fn with_limit(limit: usize) -> EdgeCache {
        EdgeCache {
            limit,
            kept: Mutex::default(),
        }
    }

    /// The projects whose tables are kept, by name.
    #[must_use]
    pub fn projects(&self) -> Vec<String> {
        let mut names: Vec<String> = self.lock().projects.keys().cloned().collect();
        names.sort();
        names
    }

    /// The edges of every document of project `project` in `store`, over
    /// `kinds`: what [`EdgeTable::build`] returns. `store` must have nothing
    /// staged.
    ///
    /// # Errors
    ///
    /// As [`EdgeTable::build`], and what [`Store::stamp`] returns.
    pub fn read(
        &self,
        kinds: &KindRegistry,
        store: &impl Store,
        project: &str,
    ) -> rdm_kernel::Result<Arc<EdgeTable>> {
        let before = self
            .take(project)
            .filter(|read| read.kinds.same_declarations(kinds));
        let known: HashMap<&RelPath, (usize, &Document)> = before
            .iter()
            .flat_map(|read| read.documents.iter().enumerate())
            .map(|(place, document)| (document.listed.path(), (place, document)))
            .collect();

        let names: Vec<&str> = kinds.kinds().map(Kind::name).collect();
        let mut documents = Vec::with_capacity(known.len());
        let mut sources = Vec::with_capacity(known.len());
        // Whether the documents, their places and their texts are as before,
        // and whether their stamps are too.
        let mut same_table = true;
        let mut same_stamps = true;
        for listed in DocumentEdges::list(kinds, store, project, &names)? {
            let Some(stamp) = store.stamp(listed.path())? else {
                continue;
            };
            let old = known
                .get(listed.path())
                .copied()
                .filter(|(_, old)| old.listed == listed);
            let (stamp, digest, source) = match old {
                Some((_, old)) if old.stamp == stamp || stamp.is_content(&old.digest) => {
                    (stamp, old.digest.clone(), Source::Kept(old.edges.clone()))
                }
                _ => {
                    let Some(text) = listed.text(store)? else {
                        continue;
                    };
                    let digest = content_digest(&text);
                    let source = match old {
                        Some((_, old)) if old.digest == digest => Source::Kept(old.edges.clone()),
                        _ => Source::Parsed(listed.read(kinds, &text)?),
                    };
                    // A stamp of the content is of what was read, which may
                    // have changed since the stamp was taken.
                    let stamp = match stamp {
                        Stamp::Content(_) => Stamp::Content(digest.clone()),
                        metadata => metadata,
                    };
                    (stamp, digest, source)
                }
            };
            same_table &= matches!(source, Source::Kept(_))
                && old.is_some_and(|(place, _)| place == documents.len());
            same_stamps &= old.is_some_and(|(_, old)| old.stamp == stamp);
            documents.push(Document {
                listed,
                stamp,
                digest,
                edges: 0..0,
            });
            sources.push(source);
        }
        drop(known);

        let table = match &before {
            Some(before) if same_table && before.documents.len() == documents.len() => {
                if same_stamps {
                    return Ok(before.table.clone());
                }
                for (document, old) in documents.iter_mut().zip(&before.documents) {
                    document.edges = old.edges.clone();
                }
                before.table.clone()
            }
            _ => {
                let old: &[Edge] = before.as_ref().map_or(&[], |before| before.table.edges());
                let mut edges = Vec::new();
                for (document, source) in documents.iter_mut().zip(sources) {
                    let start = edges.len();
                    match source {
                        Source::Kept(range) => edges.extend_from_slice(&old[range]),
                        Source::Parsed(parsed) => edges.extend(parsed),
                    }
                    document.edges = start..edges.len();
                }
                Arc::new(EdgeTable::from_edges(edges))
            }
        };
        let read = Read {
            kinds: kinds.clone(),
            documents,
            table: table.clone(),
        };
        self.keep(project, read);
        Ok(table)
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is kept of `project`, which is then the last one used.
    fn take(&self, project: &str) -> Option<Arc<Read>> {
        let mut kept = self.lock();
        kept.clock += 1;
        let used = kept.clock;
        let project = kept.projects.get_mut(project)?;
        project.used = used;
        Some(project.read.clone())
    }

    /// Keeps `read` for `project` in place of what was, if anything is worth
    /// keeping and there is room, which the projects used longest ago make.
    fn keep(&self, project: &str, read: Read) {
        let mut kept = self.lock();
        kept.projects.remove(project);
        if read.documents.is_empty() || read.weight() > self.limit {
            return;
        }
        kept.clock += 1;
        let used = kept.clock;
        let read = Arc::new(read);
        kept.projects
            .insert(project.to_string(), Project { used, read });
        while kept.weight() > self.limit {
            let oldest = kept.projects.iter().min_by_key(|(_, project)| project.used);
            let Some(oldest) = oldest.map(|(name, _)| name.clone()) else {
                break;
            };
            kept.projects.remove(&oldest);
        }
    }
}

impl Kept {
    fn weight(&self) -> usize {
        self.projects.values().map(|p| p.read.weight()).sum()
    }
}

impl Read {
    fn weight(&self) -> usize {
        self.documents.len() + self.table.edges().len()
    }
}
