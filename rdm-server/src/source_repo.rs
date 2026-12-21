//! Source-repository discovery for `change/<sha>` review anchor resolution.
//!
//! A change review's comment anchors live in the project's *source*
//! repository, so resolving them needs a readable checkout of it. The CLI
//! finds one by asking the invoking process where it is standing
//! (`rdm-cli/src/source_repo.rs`). A server has no meaningful cwd — the
//! process was started by a service manager, in a directory nobody chose for
//! this reason — so this module deliberately offers only ONE discovery route:
//! the project's configured `source.repo`, when it names a local directory.
//!
//! That is expressed by handing [`rdm_core::source_select::select_source`] a
//! [`SourceEnvironment`](rdm_core::source_select::SourceEnvironment) with
//! `in_checkout: false` and `checkout_is_plan_repo: false` *unconditionally*.
//! Those two constants are the point, not an omission: they make the server
//! structurally incapable of reading its own working directory — or the plan
//! repo — as a source repository, no matter what directory it happens to be
//! running in. Only the `ReadConfiguredLocal` cell can be reached.
//!
//! Every other outcome degrades to an explicit note, never to silence. The
//! read path's contract (`docs/change-reviews.md` § "The degrade rule") is that
//! a surface which cannot verify anchors says so — which is why the build
//! *without* the `git` feature still returns a note rather than nothing.

use rdm_host::{RepoLocation, RepoPorts, Workspace};

/// The note a surface reports when this server cannot resolve change-review
/// anchors at all.
///
/// Every cause is suffixed onto it, so the reason a reader sees always begins
/// by naming the surface and then narrows to the specific cause.
const NO_RESOLUTION_NOTE: &str = "this server does not resolve change-review anchors";

/// The repositories a server attaches to a call on one project, owned so a
/// [`Workspace`] can borrow them.
///
/// - **source**: the project's configured local `source.repo`
///   ([`source_for`]) — never the server's working directory — with its
///   location, or the note saying why there is none, which the reviews and
///   links extensions report verbatim.
/// - **plan**: where the plan repo is, and whether it is a git checkout.
///
/// It attaches no checkout: a server has no meaningful working directory.
#[derive(Default)]
pub struct WorkspaceOwner {
    #[cfg(feature = "git")]
    source: Option<rdm_git::GitSourceRepo>,
    source_location: Option<Result<RepoLocation, String>>,
    plan: Option<RepoLocation>,
}

impl WorkspaceOwner {
    /// The workspace of a call on `project` (none attaches no source) over
    /// the plan repo at `plan_root`.
    #[must_use]
    pub fn for_project(
        store: &impl rdm_kernel::store::VersionedStore,
        plan_root: &std::path::Path,
        project: Option<&str>,
    ) -> Self {
        let mut owner = WorkspaceOwner {
            plan: Some(RepoLocation {
                path: plan_root.display().to_string(),
                #[cfg(feature = "git")]
                git_checkout: rdm_git::discover_git_dir(plan_root).is_ok(),
                #[cfg(not(feature = "git"))]
                git_checkout: false,
            }),
            ..WorkspaceOwner::default()
        };
        let Some(project) = project else {
            return owner;
        };
        #[cfg(feature = "git")]
        match source_for(store, project) {
            Ok(source) => {
                let root = source.root();
                owner.source_location = Some(Ok(RepoLocation {
                    path: root.display().to_string(),
                    git_checkout: rdm_git::discover_git_dir(root).is_ok(),
                }));
                owner.source = Some(source);
            }
            Err(note) => owner.source_location = Some(Err(note)),
        }
        #[cfg(not(feature = "git"))]
        {
            let _ = (store, project);
            owner.source_location = Some(Err(format!(
                "{NO_RESOLUTION_NOTE} — this build has no git support"
            )));
        }
        owner
    }

    /// The workspace over what was found.
    #[must_use]
    #[allow(clippy::needless_update)]
    pub fn ports(&self) -> Workspace<'_> {
        Workspace {
            source: RepoPorts {
                #[cfg(feature = "git")]
                changes: self
                    .source
                    .as_ref()
                    .map(|repo| repo as &dyn rdm_kernel::source::ChangeSource),
                location: self.source_location.as_ref(),
                ..RepoPorts::default()
            },
            checkout: RepoPorts::default(),
            plan: self.plan.as_ref(),
        }
    }
}

/// Whether configured locator `locator` names a directory on this machine:
/// what makes a project's source one this server opens ([`source_for`]).
fn is_local_dir(locator: &str) -> bool {
    std::path::Path::new(locator).is_dir()
}

/// Whether `locator` can only name a repository on another machine, so
/// configuring it makes this server open nothing.
///
/// It must not name a directory here ([`WorkspaceOwner::for_project`]'s own
/// test), and it must be spelled as a remote: an `https`, `http`, `ssh` or
/// `git` URL with a host, or `user@host:path`. Everything else is taken for
/// a path — one that names nothing yet, a relative or `~` path, a `file:`
/// URL, a bare `host:path` — because a directory may appear there later.
#[must_use]
pub fn names_a_remote(locator: &str) -> bool {
    if is_local_dir(locator) {
        return false;
    }
    if let Some((scheme, rest)) = locator.split_once("://") {
        let remote = ["https", "http", "ssh", "git"]
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known));
        return remote && !rest.is_empty() && !rest.starts_with('/');
    }
    locator
        .split_once(':')
        .and_then(|(login, path)| Some((login.split_once('@')?, path)))
        .is_some_and(|((user, host), path)| {
            !user.is_empty()
                && !host.is_empty()
                && !path.is_empty()
                && !user.contains(['/', '\\'])
                && !host.contains(['/', '\\'])
        })
}

/// A readable source repository for `project`, or the note saying why there
/// is none.
///
/// # Errors
///
/// The `Err` arm is not a failure to propagate: it is the
/// `source_verification_skipped` note the caller reports verbatim. Nothing
/// here can fail a request.
#[cfg(feature = "git")]
pub fn source_for(
    store: &impl rdm_kernel::store::VersionedStore,
    project: &str,
) -> Result<rdm_git::GitSourceRepo, String> {
    use rdm_core::source_select::{
        ConfiguredSource, SourceEnvironment, SourceFallback, SourceSelection, select_source,
    };

    let source = rdm_core::io::load_project(store, project)
        .ok()
        .and_then(|doc| doc.frontmatter.source);
    let env = SourceEnvironment {
        // A server has no meaningful cwd — see the module documentation. Both
        // constants are load-bearing: they leave `ReadConfiguredLocal` as the
        // only reachable read.
        in_checkout: false,
        checkout_matches_configured: false,
        checkout_is_plan_repo: false,
        configured: source.as_ref().map(|src| ConfiguredSource {
            locator: src.repo.as_str(),
            is_local_dir: is_local_dir(&src.repo),
        }),
    };
    match select_source(&env, SourceFallback::ConfiguredLocal) {
        SourceSelection::ReadConfiguredLocal => {
            let src = source.as_ref().expect("a configured local source");
            Ok(rdm_git::GitSourceRepo::new(&src.repo))
        }
        // Unreachable by construction (`in_checkout: false`). Stated as a note
        // rather than a panic, so a future classifier change degrades instead
        // of taking the process down.
        SourceSelection::ReadCwdCheckout => Err(format!(
            "{NO_RESOLUTION_NOTE} — a server never reads its own working directory as a source repository"
        )),
        SourceSelection::Unavailable(cause) => Err(format!(
            "{NO_RESOLUTION_NOTE} — project '{project}' configures no local source repo ({})",
            describe(&cause)
        )),
    }
}

/// A short phrase naming why no configured local source was available.
///
/// Only the causes reachable with `in_checkout: false` can occur; the
/// checkout-shaped ones are mapped for exhaustiveness rather than reached.
#[cfg(feature = "git")]
fn describe(cause: &rdm_core::source_select::SourceUnavailable) -> &'static str {
    use rdm_core::source_select::SourceUnavailable as U;
    match cause {
        U::ConfiguredSourceNotLocal { .. } => "its `source.repo` is not a local directory",
        U::NoCheckoutAndNoSource | U::NoSourceConfigured => "its project.md sets no `source.repo`",
        U::NotInCheckout | U::CheckoutIsNotConfiguredSource { .. } | U::CheckoutIsPlanRepo => {
            "no local source repo resolved"
        }
    }
}

#[cfg(test)]
mod tests {
    use rdm_kernel::store::{RelPath, Store};

    /// A plan repo holding project `demo`, whose `source.repo` is `source`
    /// when given.
    fn plan_repo(source: Option<&std::path::Path>) -> (tempfile::TempDir, rdm_store_fs::FsStore) {
        let dir = tempfile::TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        if let Some(source) = source {
            let path = RelPath::new("projects/demo/project.md").unwrap();
            let text = store.read(&path).unwrap().replacen(
                "---\n",
                &format!("---\nsource:\n  repo: \"{}\"\n", source.display()),
                1,
            );
            store.write(&path, text).unwrap();
        }
        store.commit().unwrap();
        (dir, store)
    }

    #[test]
    fn the_workspace_attaches_the_configured_local_source_and_the_plan_location() {
        let source = tempfile::TempDir::new().unwrap();
        #[cfg(feature = "git")]
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(source.path())
                .env_remove("GIT_DIR")
                .env_remove("GIT_INDEX_FILE")
                .env_remove("GIT_WORK_TREE")
                .status()
                .unwrap()
                .success()
        );
        let (plan, store) = plan_repo(Some(source.path()));
        let owner = super::WorkspaceOwner::for_project(&store, plan.path(), Some("demo"));
        let workspace = owner.ports();

        let plan_location = workspace.plan.expect("the plan location is attached");
        assert_eq!(plan_location.path, plan.path().display().to_string());
        assert!(
            !plan_location.git_checkout,
            "the plan repo is not a git checkout"
        );
        assert!(
            workspace.checkout.location.is_none(),
            "a server attaches no checkout"
        );
        assert!(workspace.checkout.changes.is_none());

        let source_location = workspace.source.location.expect("the source is recorded");
        #[cfg(feature = "git")]
        {
            let location = source_location
                .as_ref()
                .expect("the configured local source");
            assert_eq!(location.path, source.path().display().to_string());
            assert!(location.git_checkout);
            assert!(workspace.source.changes.is_some());
        }
        #[cfg(not(feature = "git"))]
        {
            let note = source_location.as_ref().expect_err("no source without git");
            assert!(note.ends_with("this build has no git support"), "{note}");
        }

        // A project with no `source.repo` attaches no source, with the note
        // saying why; a call on no project records nothing.
        let (plan, store) = plan_repo(None);
        let owner = super::WorkspaceOwner::for_project(&store, plan.path(), Some("demo"));
        let note = owner
            .ports()
            .source
            .location
            .expect("the source is recorded")
            .clone()
            .expect_err("no source is configured");
        assert!(note.starts_with(super::NO_RESOLUTION_NOTE), "{note}");
        assert!(owner.ports().source.changes.is_none());
        let owner = super::WorkspaceOwner::for_project(&store, plan.path(), None);
        assert!(owner.ports().source.location.is_none());
    }

    /// Every note this module can produce begins by naming the surface, so a
    /// reader always learns *who* skipped before *why* — and never sees a
    /// null note where an explanation belongs.
    #[test]
    fn every_note_names_the_surface() {
        assert!(super::NO_RESOLUTION_NOTE.starts_with("this server does not resolve"));
    }
}
