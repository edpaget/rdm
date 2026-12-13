//! The `agent-config` extension: its manifest, which declares no
//! operations.

use rdm_extkit::Kit;
use rdm_host::{Extension, ExtensionError, Host, Manifest};
use serde_json::Value;

/// The built-in `agent-config` extension.
///
/// It registers the name and declares no operations or subscriptions:
/// `rdm agent-config` writes files into a consumer repo, which is the
/// adapter's work, not a host operation over the plan repo.
#[derive(Debug, Default)]
pub struct AgentConfigExtension;

impl AgentConfigExtension {
    /// The extension's name.
    pub const NAME: &'static str = "agent-config";

    /// The extension.
    #[must_use]
    pub fn new() -> AgentConfigExtension {
        AgentConfigExtension
    }
}

const KIT: Kit = Kit::new(AgentConfigExtension::NAME);

impl Extension for AgentConfigExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), Vec::new())
    }

    fn call(
        &mut self,
        op: &str,
        _raw: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        Err(KIT.unknown_operation(op))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_names_the_extension_and_declares_no_operations() {
        let manifest = AgentConfigExtension::new().manifest().unwrap();
        assert_eq!(manifest.name, AgentConfigExtension::NAME);
        assert!(manifest.operations.is_empty());
        assert!(manifest.subscriptions.is_empty());
    }
}
