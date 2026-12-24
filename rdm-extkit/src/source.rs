//! The source repository an operation reads.

use rdm_host::{Host, HostChangeSource, RepoFacet, RepoRole};

/// The project's source repository as `host` attaches it.
///
/// # Errors
///
/// Why there is none to read: the reason the host recorded, or that the
/// recorded place is not a git checkout, or that nothing is attached. It is
/// worded to follow a colon, so each extension refuses in its own words.
pub fn attached(host: &dyn Host) -> Result<HostChangeSource<'_>, String> {
    if host.repo_attached(RepoRole::Source, RepoFacet::Changes) {
        return Ok(HostChangeSource::new(host, RepoRole::Source));
    }
    Err(match host.repo_location(RepoRole::Source) {
        Some(Err(reason)) => reason,
        Some(Ok(location)) => format!("{} is not a git checkout", location.path),
        None => "no source repository is attached to this call".to_string(),
    })
}
