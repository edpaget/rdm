use rdm_core::config::Config;
use rdm_core::error::Error;
use rdm_kernel::store::{MemoryStore, Store};

fn make_store() -> MemoryStore {
    MemoryStore::new()
}

/// A path an old `rdm index` (now removed) used to write, spelled here rather
/// than built by a `paths::` helper since rdm has no generated-path builders.
/// Used only to assert that nothing writes it any more.
fn index_md() -> rdm_kernel::store::RelPath {
    rdm_kernel::store::RelPath::new("INDEX.md").unwrap()
}

// -- Write + Load round-trip tests --

#[test]
fn load_project_success() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "Fantasy Baseball Manager").unwrap();
    let doc = rdm_core::io::load_project(&store, "fbm").unwrap();
    assert_eq!(doc.frontmatter.name, "fbm");
    assert_eq!(doc.frontmatter.title, "Fantasy Baseball Manager");
}

#[test]
fn load_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::io::load_project(&store, "nonexistent");
    assert!(matches!(result, Err(Error::ProjectNotFound(ref s)) if s == "nonexistent"));
}

// -- Init tests --

#[test]
fn init_creates_structure() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();

    assert!(store.exists(&rdm_core::paths::config_path()));
    assert!(
        !store.exists(&index_md()),
        "init must not seed a generated INDEX.md — nothing maintains it"
    );

    // Config should be parseable
    let toml_str = store.read(&rdm_core::paths::config_path()).unwrap();
    Config::from_toml(&toml_str).unwrap();
}

#[test]
fn load_config_after_init() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let config = rdm_core::io::load_config(&store).unwrap();
    assert_eq!(config.default_project, None);
}

#[test]
fn load_config_not_found() {
    let store = make_store();
    let result = rdm_core::io::load_config(&store);
    assert!(matches!(result, Err(Error::ConfigNotFound)));
}

#[test]
fn init_already_initialized() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_core::ops::init::init(&mut store);
    assert!(matches!(result, Err(Error::AlreadyInitialized)));
}

// -- Project tests --

#[test]
fn create_project_success() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "Fantasy Baseball Manager").unwrap();

    // Verify project file exists by loading it
    let doc = rdm_core::io::load_project(&store, "fbm").unwrap();
    assert_eq!(doc.frontmatter.name, "fbm");
}

#[test]
fn create_project_duplicate() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "Fantasy Baseball Manager").unwrap();
    let result = rdm_core::ops::project::create_project(&mut store, "fbm", "Duplicate");
    assert!(matches!(result, Err(Error::DuplicateSlug(ref s)) if s == "fbm"));
}

#[test]
fn list_projects_empty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    assert_eq!(
        rdm_core::ops::project::list_projects(&store).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn list_projects_sorted() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "zzz", "Last").unwrap();
    rdm_core::ops::project::create_project(&mut store, "aaa", "First").unwrap();
    rdm_core::ops::project::create_project(&mut store, "mmm", "Middle").unwrap();
    let projects = rdm_core::ops::project::list_projects(&store).unwrap();
    assert_eq!(projects, vec!["aaa", "mmm", "zzz"]);
}
