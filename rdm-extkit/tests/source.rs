//! Which revisions of a source repository `rdm_extkit::source` lets an
//! operation read, for whom, and what it says of the others.

use std::cell::RefCell;
use std::collections::BTreeMap;

use rdm_extkit::Kit;
use rdm_extkit::source::{RevisionError, refuse_unreachable, resolve};
use rdm_host::adapter::ACCESS_CONTEXT;
use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    CallContext, Error, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, Manifest,
    OperationSpec, Ports, RepoPorts, Workspace,
};
use rdm_kernel::KindRegistry;
use rdm_kernel::source::{ChangeSource, MemorySourceRepo, SourceEntry, SourceListing, SourceRepo};
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};

const KIT: Kit = Kit::new("acme");

fn on_main() -> String {
    "a".repeat(40)
}

fn stashed() -> String {
    "b".repeat(40)
}

/// A repository whose `main` is reachable and whose `stash` and `HEAD` are
/// not, which records what it is asked; or one that cannot be asked.
struct Repo {
    revisions: MemorySourceRepo,
    broken: bool,
    calls: RefCell<Vec<String>>,
}

impl Repo {
    fn new() -> Repo {
        Repo {
            revisions: MemorySourceRepo::new()
                .with_rev("main", &on_main())
                .with_rev("stash", &stashed())
                .with_rev("HEAD", &stashed()),
            broken: false,
            calls: RefCell::default(),
        }
    }

    fn broken() -> Repo {
        Repo {
            broken: true,
            ..Repo::new()
        }
    }

    fn asked(&self, call: String) -> rdm_kernel::Result<()> {
        self.calls.borrow_mut().push(call);
        if self.broken {
            return Err(rdm_kernel::Error::Git("git is broken".to_string()));
        }
        Ok(())
    }
}

impl SourceRepo for Repo {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.asked(format!("rev_parse {rev}"))?;
        self.revisions.rev_parse(rev)
    }

    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
        self.revisions.read_at(rev, path)
    }

    fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
        self.revisions.list_at(rev, dir)
    }

    fn unified_diff(&self, _: &str, _: &str, _: &str) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }

    fn location(&self) -> Option<String> {
        Some("/src/demo".to_string())
    }
}

impl ChangeSource for Repo {
    fn merge_base(&self, _: &str, _: &str) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        Ok(None)
    }

    fn is_reachable(&self, commit: &str) -> rdm_kernel::Result<bool> {
        self.asked(format!("is_reachable {commit}"))?;
        Ok(commit == on_main())
    }
}

#[test]
fn a_revision_something_leads_to_resolves_to_its_commit() {
    let repo = Repo::new();
    assert_eq!(resolve(&repo, Some("main"), "at").unwrap(), on_main());
}

#[test]
fn no_revision_is_head_whatever_leads_to_it() {
    let repo = Repo::new();
    assert_eq!(resolve(&repo, None, "at").unwrap(), stashed());
    assert_eq!(*repo.calls.borrow(), ["rev_parse HEAD"]);
}

#[test]
fn a_revision_nothing_leads_to_is_refused_and_so_is_a_missing_one() {
    let repo = Repo::new();
    match resolve(&repo, Some("stash"), "head").unwrap_err() {
        RevisionError::Unreachable {
            rev,
            location,
            input,
        } => assert_eq!((&*rev, &*location, input), ("stash", "/src/demo", "head")),
        other => panic!("{other:?}"),
    }
    match resolve(&repo, Some("v9"), "base").unwrap_err() {
        RevisionError::Missing {
            rev,
            location,
            input,
        } => assert_eq!((&*rev, &*location, input), ("v9", "/src/demo", "base")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_repository_that_cannot_be_asked_is_its_own_error() {
    let err = resolve(&Repo::broken(), Some("main"), "at").unwrap_err();
    assert!(matches!(err, RevisionError::Source(_)), "{err:?}");
}

/// `acme`, whose `acme.check` holds its input's `at` to the rule.
struct Acme;

impl Extension for Acme {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(Manifest {
            name: "acme".to_string(),
            version: Version::new(1, 0, 0),
            api: VersionReq::parse("^0.1.15").unwrap(),
            requires: BTreeMap::new(),
            operations: vec![OperationSpec {
                name: "acme.check".to_string(),
                summary: "Check a revision".to_string(),
                input: json!({}),
                output: json!({}),
                mutates: false,
                hints: Default::default(),
                renders: Vec::new(),
                view: false,
            }],
            subscriptions: Vec::new(),
            routes: Vec::new(),
            assets: Vec::new(),
            slots: Vec::new(),
            fields: Vec::new(),
        })
    }

    fn call(
        &mut self,
        _: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        refuse_unreachable(host, input["at"].as_str().unwrap(), "at")
            .map_err(|err| KIT.revision(err))?;
        Ok(Value::Null)
    }
}

/// What `acme.check` answers of `rev` in `repo`, called with `access` as the
/// context's `adapter.access`.
fn checked(repo: Option<&Repo>, access: Option<Value>, rev: &str) -> Result<Value, Error> {
    let kinds = KindRegistry::new();
    let mut store = MemoryStore::new();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(Acme))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let mut context = CallContext::new(None);
    if let Some(access) = access {
        context = context.with_entry(ACCESS_CONTEXT, access).unwrap();
    }
    let workspace = Workspace {
        source: RepoPorts {
            changes: repo.map(|repo| repo as &dyn ChangeSource),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    let ports = Ports::new(&mut store, &context).with_workspace(workspace);
    host.call(ports, "acme.check", json!({ "at": rev }))
        .map(|outcome| outcome.output)
}

#[test]
fn a_call_for_somebody_else_is_refused_what_nothing_leads_to() {
    // A malformed entry says as much as a level does: somebody else asks.
    for access in [json!("read"), json!("sync"), Value::Null] {
        let repo = Repo::new();
        let err = checked(Some(&repo), Some(access.clone()), "stash").unwrap_err();
        let err = ExtensionError::from(err);
        assert_eq!(err.code, "acme.revision-unreachable", "{access}: {err}");
        checked(Some(&repo), Some(access), "main").unwrap();
    }
}

#[test]
fn a_call_for_the_user_of_this_machine_is_not_checked() {
    let repo = Repo::new();
    checked(Some(&repo), None, "stash").unwrap();
    assert!(repo.calls.borrow().is_empty(), "{:?}", repo.calls);
}

#[test]
fn what_the_operation_words_itself_is_left_to_it() {
    let read = || Some(json!("read"));
    checked(None, read(), "stash").unwrap();
    checked(Some(&Repo::new()), read(), "v9").unwrap();
}

#[test]
fn a_repository_that_cannot_say_is_not_read() {
    let err = checked(Some(&Repo::broken()), Some(json!("read")), "main").unwrap_err();
    let err = ExtensionError::from(err);
    assert_eq!(err.class, ErrorClass::Internal, "{err}");
    assert!(err.message.contains("git is broken"), "{err}");
}

#[test]
fn each_refusal_has_the_extension_s_code_its_class_and_the_way_out() {
    let text = str::to_string;
    let missing = KIT.revision(RevisionError::Missing {
        rev: text("v9"),
        location: text("/src/demo"),
        input: "at",
    });
    assert_eq!(missing.code, "acme.revision-missing");
    assert_eq!(missing.class, ErrorClass::NotFound);
    assert_eq!(
        missing.message,
        "the revision `v9` is not in /src/demo — fetch it, or name another with `at`"
    );
    let unreachable = KIT.revision(RevisionError::Unreachable {
        rev: text("stash"),
        location: text("/src/demo"),
        input: "head",
    });
    assert_eq!(unreachable.code, "acme.revision-unreachable");
    assert_eq!(unreachable.class, ErrorClass::Refused);
    assert_eq!(
        unreachable.message,
        "the revision `stash` is in /src/demo but on no branch, remote-tracking branch or tag, \
         so what it holds is not shown — create a branch at it, or name another with `head`"
    );
    let git = || rdm_kernel::Error::Git("git is broken".to_string());
    let source = KIT.revision(git().into());
    let core = KIT.core(git().into());
    assert_eq!(
        (source.code, source.class, source.message),
        (core.code, core.class, core.message)
    );
}
