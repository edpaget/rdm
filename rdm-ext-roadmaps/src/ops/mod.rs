//! Roadmap and phase operations, moved here from `rdm_core::ops::{roadmap,
//! phase, next}`. They read and write the roadmap and phase kinds through
//! `rdm-core`'s typed view (`rdm_core::io`), which stays in core with the
//! kinds' declaration.

/// Next-actionable-phase selection for a single roadmap.
pub mod next;
/// Phase operations: list filter, create, update, remove, resolve, stems.
pub mod phase;
/// Reorganizing a roadmap's phases in place: renumber and split.
pub mod reorder;
/// Roadmap operations: create, update, delete, list, archive, split,
/// dependencies.
pub mod roadmap;

pub use phase::CreatePhase;
pub use roadmap::CreateRoadmap;

/// Test helpers for the "a write keeps frontmatter keys no type declares"
/// tests, mirroring `rdm_core::document`'s own.
#[cfg(test)]
pub(crate) mod unknown_keys_support {
    use rdm_kernel::store::{RelPath, Store};

    /// Top-level keys no frontmatter type declares, as another tool might
    /// write them.
    pub(crate) const BLOCK: &str =
        "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n";

    /// Where the frontmatter of `content` ends: the start of the line of its
    /// closing `---`.
    fn frontmatter_end(content: &str) -> usize {
        content[3..].find("\n---\n").unwrap() + 4
    }

    /// Adds [`BLOCK`] at the end of the frontmatter of the document stored
    /// at `path`.
    pub(crate) fn add_unknown_keys(store: &mut impl Store, path: &RelPath) {
        let content = store.read(path).unwrap();
        let end = frontmatter_end(&content);
        let content = format!("{}{BLOCK}{}", &content[..end], &content[end..]);
        store.write(path, content).unwrap();
    }

    /// The frontmatter of the document stored at `path`, without its
    /// delimiters.
    pub(crate) fn stored_frontmatter(store: &impl Store, path: &RelPath) -> String {
        let content = store.read(path).unwrap();
        content[4..frontmatter_end(&content)].to_string()
    }
}
