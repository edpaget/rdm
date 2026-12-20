/// Model introspection types: the kernel's ([`rdm_kernel::describe`]),
/// re-exported here so the kinds spell `rdm_core::describe::{EntityInfo,
/// FieldInfo}` as they always have.
///
/// Each kind declares its entry through its
/// [`KindHooks::describe`](crate::kind::KindHooks::describe) hook; the
/// listing `rdm describe` prints (`all_entities`) is the projects
/// extension's (`rdm_ext_projects::describe`). Phase 9 removes this
/// re-export.
pub use rdm_kernel::describe::{EntityInfo, FieldInfo, ValueFlagInfo};
