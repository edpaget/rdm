//! The binary's extension host: the built-in extensions compiled in by
//! cargo feature, registered on rdm's own kinds.

use rdm_host::ExtensionHost;

/// The extension host over `rdm_core::builtin_kinds::builtin()`, with every
/// built-in extension this build compiled in: the `kernel` extension
/// always, and `tasks` under the `ext-tasks` feature.
pub(crate) fn builtin_host() -> ExtensionHost<'static> {
    let builder = ExtensionHost::builder(rdm_core::builtin_kinds::builtin());
    #[cfg(feature = "ext-tasks")]
    let builder = builder.extension(Box::new(rdm_ext_tasks::TasksExtension::new()));
    builder.build()
}
