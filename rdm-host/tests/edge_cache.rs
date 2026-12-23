//! [`EdgeCache`]: what is read again and what is not, and that a kept table
//! is the one a build returns.
//!
//! The kind `item` counts, per thread, how often one of its documents is
//! parsed: its view check runs once each time.

mod support;

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rdm_host::{EdgeCache, EdgeQuery, ExtensionHost, Host, Ports};
use rdm_kernel::edge::EdgeTable;
use rdm_kernel::error::ViewError;
use rdm_kernel::kind::{
    Backlink, ContributedField, DocRef, KindHooks, KindRegistry, KindSpec, Layout, Parts,
    ReferenceField, Roles,
};
use rdm_kernel::store::{DirEntry, MemoryStore, RelPath, Stamp};
use rdm_kernel::{Doc, Store};
use rdm_store_fs::FsStore;
use serde_json::json;
use support::{CountingStore, ScriptedExtension, context, failure};

thread_local! {
    static PARSED: Cell<usize> = const { Cell::new(0) };
}

fn count(_: &RelPath, _: &str) -> Result<(), ViewError> {
    PARSED.set(PARSED.get() + 1);
    Ok(())
}

const ITEM: KindSpec = KindSpec {
    name: "item",
    id: "{item}",
    layouts: &[Layout {
        name: "active",
        template: "projects/{project}/items/{item}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: None,
        status: None,
        searchable: false,
        ref_keys: &[],
        commit: None,
        statuses: &[],
    },
    references: &[ReferenceField {
        field: "follows",
        rel: "follows",
        relative: "item/{value}",
        backlinks: Backlink::Onward,
        link_floor: false,
    }],
    view_check: Some(count),
    hooks: KindHooks::NONE,
    parts: Some(Parts {
        field: "notes",
        name: "note",
        number: "n",
        body: "text",
        fragment: None,
    }),
};

fn registry(spec: KindSpec) -> KindRegistry {
    let mut kinds = KindRegistry::new();
    kinds.register(spec).unwrap();
    kinds
}

fn path_in(project: &str, id: &str) -> RelPath {
    RelPath::new(&format!("projects/{project}/items/{id}.md")).unwrap()
}

/// An item with one body link, to `target`.
fn linking(target: &str) -> String {
    format!("---\nt: x\n---\n[on](rdm:item/{target})\n")
}

/// Writes item `id` of project `p` and commits it.
fn put(store: &mut impl Store, id: &str, text: &str) {
    store.write(&path_in("p", id), text.to_string()).unwrap();
    store.commit().unwrap();
}

/// Reads project `p`'s table and returns its edges as `source -> target`,
/// with how many documents that parsed.
fn read(cache: &EdgeCache, store: &impl Store) -> (Vec<String>, usize) {
    let before = PARSED.get();
    let table = cache.read(&registry(ITEM), store, "p").unwrap();
    (edges(&table), PARSED.get() - before)
}

fn edges(table: &EdgeTable) -> Vec<String> {
    let edges = table.edges().iter();
    edges
        .map(|edge| format!("{} -> {}", edge.source.id(), edge.target))
        .collect()
}

/// A plan repo in a directory, whose items a test writes behind the back of
/// the store that reads them.
struct Files(tempfile::TempDir);

impl Files {
    fn new(items: &[(&str, &str)]) -> Files {
        let files = Files(tempfile::tempdir().unwrap());
        fs::create_dir_all(files.item("x").parent().unwrap()).unwrap();
        for (id, target) in items {
            fs::write(files.item(id), linking(target)).unwrap();
        }
        files
    }

    fn item(&self, id: &str) -> PathBuf {
        self.0.path().join(path_in("p", id).as_str())
    }

    fn store(&self) -> FsStore {
        FsStore::new(self.0.path())
    }
}

#[test]
fn two_reads_of_an_unchanged_project_build_once() {
    let cache = EdgeCache::new();
    let mut store = CountingStore::new(MemoryStore::new());
    for (id, target) in [("a", "b"), ("b", "c"), ("c", "a")] {
        put(&mut store, id, &linking(target));
    }
    let expected = ["a -> rdm:item/b", "b -> rdm:item/c", "c -> rdm:item/a"];
    assert_eq!(read(&cache, &store).0, expected);
    assert_eq!(store.reads(), 3, "each document is read once");
    assert_eq!(read(&cache, &store).0, expected);
    assert_eq!(store.reads(), 3, "and never again");

    // A file this young may be read again, to see whether it changed.
    let cache = EdgeCache::new();
    let files = Files::new(&[("a", "b"), ("b", "a")]);
    let expected = vec!["a -> rdm:item/b".to_string(), "b -> rdm:item/a".to_string()];
    assert_eq!(read(&cache, &files.store()), (expected.clone(), 2));
    assert_eq!(read(&cache, &files.store()), (expected, 0));
}

#[test]
fn a_write_through_another_store_rebuilds() {
    let cache = EdgeCache::new();
    let files = Files::new(&[("a", "b"), ("b", "c"), ("c", "a")]);
    assert_eq!(read(&cache, &files.store()).1, 3);

    put(&mut files.store(), "b", &linking("a"));
    let (edges, parsed) = read(&cache, &files.store());
    assert_eq!(
        edges,
        ["a -> rdm:item/b", "b -> rdm:item/a", "c -> rdm:item/a"]
    );
    assert_eq!(parsed, 1, "only what changed is parsed");

    // One before the others, and one gone.
    put(&mut files.store(), "Z", &linking("c"));
    let (edges, parsed) = read(&cache, &files.store());
    assert_eq!(edges.len(), 4, "{edges:?}");
    assert_eq!(edges[0], "Z -> rdm:item/c");
    assert_eq!(parsed, 1);
    let mut other = files.store();
    other.delete(&path_in("p", "a")).unwrap();
    other.commit().unwrap();
    let (edges, parsed) = read(&cache, &files.store());
    assert_eq!(
        edges,
        ["Z -> rdm:item/c", "b -> rdm:item/a", "c -> rdm:item/a"]
    );
    assert_eq!(parsed, 0);
}

#[test]
fn a_file_edited_on_disk_rebuilds() {
    let cache = EdgeCache::new();
    let files = Files::new(&[("a", "b"), ("b", "c")]);
    assert_eq!(read(&cache, &files.store()).1, 2);
    fs::write(files.item("a"), linking("a")).unwrap();
    let (edges, parsed) = read(&cache, &files.store());
    assert_eq!(edges, ["a -> rdm:item/a", "b -> rdm:item/c"]);
    assert_eq!(parsed, 1);

    fs::remove_file(files.item("b")).unwrap();
    assert_eq!(read(&cache, &files.store()).0, ["a -> rdm:item/a"]);
}

/// The store tells an old file by its metadata, so nothing but that can give
/// this edit away: its length and its modification time are as before.
#[cfg(unix)]
#[test]
fn a_same_size_edit_with_its_time_restored_rebuilds() {
    let cache = EdgeCache::new();
    let files = Files::new(&[("a", "b"), ("b", "a")]);
    let old = |id| {
        let started = Instant::now();
        loop {
            match files.store().stamp(&path_in("p", id)).unwrap().unwrap() {
                Stamp::Metadata { .. } => return,
                Stamp::Content(_) => {
                    assert!(started.elapsed() < Duration::from_secs(20), "never old");
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    };
    old("a");
    old("b");
    assert_eq!(read(&cache, &files.store()).1, 2);

    let modified = fs::metadata(files.item("a")).unwrap().modified().unwrap();
    fs::write(files.item("a"), linking("a")).unwrap();
    let file = fs::File::options()
        .append(true)
        .open(files.item("a"))
        .unwrap();
    file.set_modified(modified).unwrap();
    drop(file);
    assert_eq!(
        fs::metadata(files.item("a")).unwrap().modified().unwrap(),
        modified
    );
    let expected = vec!["a -> rdm:item/a".to_string(), "b -> rdm:item/a".to_string()];
    assert_eq!(read(&cache, &files.store()), (expected.clone(), 1));

    // Nor is it parsed again when its stamp changes as it grows old.
    old("a");
    assert_eq!(read(&cache, &files.store()), (expected, 0));
}

/// A store in which item `a` gets another text just after its stamp is
/// taken, and another just after it is read, once each.
struct Changing {
    inner: RefCell<MemoryStore>,
    after_stamp: RefCell<Option<String>>,
    after_read: RefCell<Option<String>>,
}

impl Changing {
    fn change(&self, path: &RelPath, to: &RefCell<Option<String>>) {
        if *path == path_in("p", "a")
            && let Some(text) = to.borrow_mut().take()
        {
            put(&mut *self.inner.borrow_mut(), "a", &text);
        }
    }
}

impl Store for Changing {
    fn read(&self, path: &RelPath) -> rdm_kernel::Result<String> {
        let text = self.inner.borrow().read(path);
        self.change(path, &self.after_read);
        text
    }

    fn exists(&self, path: &RelPath) -> bool {
        self.inner.borrow().exists(path)
    }

    fn list(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>> {
        self.inner.borrow().list(path)
    }

    fn write(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()> {
        self.inner.get_mut().write(path, content)
    }

    fn delete(&mut self, path: &RelPath) -> rdm_kernel::Result<()> {
        self.inner.get_mut().delete(path)
    }

    fn commit(&mut self) -> rdm_kernel::Result<()> {
        self.inner.get_mut().commit()
    }

    fn discard(&mut self) {
        self.inner.get_mut().discard();
    }

    fn stamp(&self, path: &RelPath) -> rdm_kernel::Result<Option<Stamp>> {
        let stamp = self.inner.borrow().stamp(path);
        self.change(path, &self.after_stamp);
        stamp
    }
}

#[test]
fn a_document_changed_while_the_table_is_built_is_read_again() {
    // The last text is a new one, or the one the stamp was taken of.
    for last in ["d", "b"] {
        let cache = EdgeCache::new();
        let mut store = Changing {
            inner: RefCell::new(MemoryStore::new()),
            after_stamp: RefCell::new(Some(linking("c"))),
            after_read: RefCell::new(Some(linking(last))),
        };
        put(store.inner.get_mut(), "a", &linking("b"));
        assert_eq!(read(&cache, &store).0, ["a -> rdm:item/c"]);
        let expected = format!("a -> rdm:item/{last}");
        assert_eq!(read(&cache, &store).0, [expected]);
    }
}

#[test]
fn another_registry_does_not_reuse_a_table() {
    let cache = EdgeCache::new();
    let mut store = MemoryStore::new();
    put(&mut store, "a", "---\nfollows: b\n---\n");
    let plain = registry(KindSpec {
        references: &[],
        ..ITEM
    });
    let unchecked = registry(KindSpec {
        view_check: None,
        ..ITEM
    });
    assert!(registry(ITEM).same_declarations(&registry(ITEM)));
    assert!(!registry(ITEM).same_declarations(&unchecked));
    for _ in 0..2 {
        assert_eq!(read(&cache, &store).0, ["a -> rdm:item/b"]);
        let table = cache.read(&plain, &store, "p").unwrap();
        assert_eq!(edges(&table), Vec::<String>::new());
    }
}

#[test]
fn a_registry_with_another_contribution_does_not_reuse_a_table() {
    let cache = EdgeCache::new();
    let mut store = MemoryStore::new();
    put(&mut store, "a", "---\nacme_blocks: rdm:item/b\n---\n");
    let plain = registry(ITEM);
    let mut blocking = registry(ITEM);
    let blocks = ContributedField {
        extension: "acme-dag",
        field: "acme_blocks",
        rel: Some("blocks"),
    };
    blocking.contribute("item", blocks).unwrap();
    for _ in 0..2 {
        for (kinds, rel) in [(&plain, "refers-to"), (&blocking, "blocks")] {
            let table = cache.read(kinds, &store, "p").unwrap();
            let rels: Vec<&str> = table.edges().iter().map(|edge| edge.rel).collect();
            assert_eq!(rels, [rel]);
        }
    }
}

#[test]
fn the_cache_evicts_past_its_limit() {
    let kinds = registry(ITEM);
    // A project of one item weighs two: the document and its edge.
    let cache = EdgeCache::with_limit(4);
    let mut store = MemoryStore::new();
    for project in ["p", "q", "r"] {
        let path = path_in(project, "a");
        store.write(&path, linking("b")).unwrap();
    }
    for id in ["a", "b", "c"] {
        store.write(&path_in("big", id), linking("b")).unwrap();
    }
    store.commit().unwrap();
    for project in ["p", "q", "p", "r"] {
        cache.read(&kinds, &store, project).unwrap();
    }
    assert_eq!(cache.projects(), ["p", "r"], "`q` was used longest ago");
    let big = cache.read(&kinds, &store, "big").unwrap();
    assert_eq!(big.edges().len(), 3);
    assert_eq!(cache.projects(), ["p", "r"], "`big` does not fit at all");
}

#[test]
fn an_absent_project_is_not_kept() {
    let cache = EdgeCache::new();
    let mut store = MemoryStore::new();
    assert_eq!(read(&cache, &store).0, Vec::<String>::new());
    assert_eq!(cache.projects(), Vec::<String>::new());

    // Nor is one whose documents are all gone.
    put(&mut store, "a", &linking("b"));
    read(&cache, &store);
    assert_eq!(cache.projects(), ["p"]);
    store.delete(&path_in("p", "a")).unwrap();
    store.commit().unwrap();
    assert_eq!(read(&cache, &store).0, Vec::<String>::new());
    assert_eq!(cache.projects(), Vec::<String>::new());
}

#[test]
fn a_cached_table_equals_a_built_one() {
    let kinds = registry(ITEM);
    let cache = EdgeCache::new();
    let mut store = MemoryStore::new();
    // A body link, a reference field, a link in another field, one in a
    // part's body and one in a part's other field; and items without any.
    let every = "---\nfollows: b\nsee: rdm:src@abc1234\nnotes:\n- n: 1\n  text: '[c](rdm:item/c)'\n  \
                 by: rdm:item/d\n---\n[b](rdm:item/b), [f](rdm:src/lib.rs#L1)\n";
    let none = "---\nt: x\n---\nNothing.\n";
    for (id, text) in [("m", every), ("n", none), ("o", every), ("p", none)] {
        put(&mut store, id, text);
    }
    let same = |store: &MemoryStore| {
        let built = EdgeTable::build(&kinds, store, "p").unwrap();
        for _ in 0..2 {
            assert_eq!(*cache.read(&kinds, store, "p").unwrap(), built);
        }
        built.edges().len()
    };
    assert_eq!(same(&store), 12);
    // One item more before, between and after the others; one changed; one
    // gone.
    for id in ["a", "nn", "z"] {
        put(&mut store, id, every);
        same(&store);
    }
    put(&mut store, "n", every);
    assert_eq!(same(&store), 36);
    store.delete(&path_in("p", "m")).unwrap();
    store.commit().unwrap();
    assert_eq!(same(&store), 30);
}

/// The edges `edge.list` gives, and how many documents were read for it.
fn listed(
    host: &mut ExtensionHost<'_>,
    store: &mut CountingStore<MemoryStore>,
    cache: Option<&EdgeCache>,
) -> (usize, usize) {
    let before = store.reads();
    let mut ports = Ports::new(store, context());
    if let Some(cache) = cache {
        ports = ports.with_edge_cache(cache);
    }
    let listed = host.call(ports, "edge.list", json!({ "project": "p" }));
    let listed = listed.unwrap().output.as_array().unwrap().len();
    (listed, store.reads() - before)
}

#[test]
fn without_a_cache_every_read_builds() {
    let kinds = registry(ITEM);
    let mut host = ExtensionHost::builder(&kinds).build();
    let mut store = CountingStore::new(MemoryStore::new());
    put(&mut store, "a", &linking("b"));
    put(&mut store, "b", &linking("a"));
    for _ in 0..3 {
        assert_eq!(listed(&mut host, &mut store, None), (2, 2));
    }
    let cache = EdgeCache::new();
    assert_eq!(listed(&mut host, &mut store, Some(&cache)), (2, 2));
    assert_eq!(listed(&mut host, &mut store, Some(&cache)), (2, 0));
}

/// The call reads the edges of `p` before and after it stages an item there,
/// and those of `q`, where it stages the first item. It then fails, so what
/// it staged was never anybody else's to see.
#[test]
fn a_call_reads_its_own_writes_and_leaves_none_in_the_cache() {
    let kinds = registry(ITEM);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sees = seen.clone();
    let extension = ScriptedExtension::new("alpha").op("alpha.try", true, move |_, host| {
        let look = |project: &str, host: &dyn Host| {
            let edges = host.edges(project, &EdgeQuery::default()).unwrap();
            sees.lock().unwrap().push(edges.len());
        };
        look("p", host);
        let doc = Doc::parse(&linking("a")).unwrap();
        for project in ["p", "q"] {
            host.put(project, &DocRef::new("item", "b"), &doc)?;
            look(project, host);
        }
        Err(failure("it gave up"))
    });
    let mut host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    let mut store = CountingStore::new(MemoryStore::new());
    put(&mut store, "a", &linking("b"));
    let cache = EdgeCache::new();
    let ports = Ports::new(&mut store, context()).with_edge_cache(&cache);
    host.call(ports, "alpha.try", json!({})).unwrap_err();
    assert_eq!(*seen.lock().unwrap(), [1, 2, 1]);
    assert_eq!(cache.projects(), ["p"], "`q` holds nothing committed");
    assert_eq!(listed(&mut host, &mut store, Some(&cache)), (1, 0));
}
