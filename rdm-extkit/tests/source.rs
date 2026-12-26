//! Which revisions of a source repository `rdm_extkit::source` lets an
//! operation read, for whom, and what it says of the others.

use std::cell::RefCell;
use std::collections::BTreeMap;

use rdm_extkit::Kit;
use rdm_extkit::source::{CallerSource, RevisionError, attached, refuse_unreachable, resolve};
use rdm_host::adapter::ACCESS_CONTEXT;
use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    CallContext, Error, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, Manifest,
    OperationSpec, Ports, RepoLocation, RepoPorts, Workspace,
};
use rdm_kernel::KindRegistry;
use rdm_kernel::source::{
    ChangeSource, MemorySourceRepo, SourceEntry, SourceHistory, SourceListing, SourceRepo,
};
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};

const KIT: Kit = Kit::new("acme");

fn on_main() -> String {
    "a".repeat(40)
}

fn stashed() -> String {
    "b".repeat(40)
}

/// The commit before [`on_main`].
fn before_main() -> String {
    "c".repeat(40)
}

/// A repository whose `main` is reachable and whose `stash` and `HEAD` are
/// not, which records what it is asked and refuses an option, as git's does;
/// or one that cannot be asked.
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
                .with_rev("HEAD", &stashed())
                .with_rev(&on_main(), &on_main())
                .with_rev(&stashed(), &stashed())
                .with_rev(&before_main(), &before_main())
                .with_rev(&format!("{}~1", on_main()), &before_main())
                .with_file(&on_main(), "a.rs", "on main")
                .with_file(&before_main(), "a.rs", "before main")
                .with_file(&stashed(), "a.rs", "stashed"),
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
        if rev.starts_with('-') {
            return Err(rdm_kernel::Error::InvalidRevisionInput(rev.to_string()));
        }
        self.revisions.rev_parse(rev)
    }

    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
        self.asked(format!("read_at {rev} {path}"))?;
        self.revisions.read_at(rev, path)
    }

    fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
        self.asked(format!("list_at {rev} {dir}"))?;
        self.revisions.list_at(rev, dir)
    }

    fn read_object(&self, id: &str) -> rdm_kernel::Result<Option<Vec<u8>>> {
        self.asked(format!("read_object {id}"))?;
        Ok(Some(b"object".to_vec()))
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        self.asked(format!("unified_diff {base} {head} {path}"))?;
        Ok(Some("diff".to_string()))
    }

    fn history_at(&self, rev: &str, days: u32) -> rdm_kernel::Result<SourceHistory> {
        self.asked(format!("history_at {rev} {days}"))?;
        self.revisions.history_at(rev, days)
    }

    fn location(&self) -> Option<String> {
        Some("/src/demo".to_string())
    }
}

impl ChangeSource for Repo {
    fn merge_base(&self, a: &str, b: &str) -> rdm_kernel::Result<Option<String>> {
        self.asked(format!("merge_base {a} {b}"))?;
        Ok(Some(before_main()))
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        self.asked("current_branch".to_string())?;
        Ok(Some("main".to_string()))
    }

    fn is_reachable(&self, commit: &str) -> rdm_kernel::Result<bool> {
        self.asked(format!("is_reachable {commit}"))?;
        Ok(commit == on_main() || commit == before_main())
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

/// What a test asks inside a call.
type Ask = Box<dyn Fn(&dyn Host) -> Result<Value, ExtensionError> + Send>;

/// `acme`, whose `acme.check` asks what a test gives it.
struct Acme(Ask);

impl Extension for Acme {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(Manifest {
            name: "acme".to_string(),
            version: Version::new(1, 0, 0),
            api: VersionReq::parse("^0.1.16").unwrap(),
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

    fn call(&mut self, _: &str, _: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        (self.0)(host)
    }
}

/// What `ask` answers in a call that has `repo` attached and `access` as its
/// context's `adapter.access`.
fn in_call(repo: Option<&Repo>, access: Option<Value>, ask: Ask) -> Result<Value, Error> {
    let kinds = KindRegistry::new();
    let mut store = MemoryStore::new();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(Acme(ask)))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let mut context = CallContext::new(None);
    if let Some(access) = access {
        context = context.with_entry(ACCESS_CONTEXT, access).unwrap();
    }
    let location = Ok(RepoLocation {
        path: "/src/demo".to_string(),
        git_checkout: true,
    });
    let workspace = Workspace {
        source: RepoPorts {
            changes: repo.map(|repo| repo as &dyn ChangeSource),
            location: repo.map(|_| &location),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    let ports = Ports::new(&mut store, &context).with_workspace(workspace);
    host.call(ports, "acme.check", json!({}))
        .map(|outcome| outcome.output)
}

/// Whether [`refuse_unreachable`] lets `rev` pass, in [`in_call`].
fn checked(repo: Option<&Repo>, access: Option<Value>, rev: &str) -> Result<Value, Error> {
    let rev = rev.to_string();
    let ask = move |host: &dyn Host| {
        refuse_unreachable(host, &rev, "at").map_err(|err| KIT.revision(err))?;
        Ok(Value::Null)
    };
    in_call(repo, access, Box::new(ask))
}

/// What `ask` gets from the [`CallerSource`] of a call for somebody else.
fn remotely<T: std::fmt::Debug>(
    repo: &Repo,
    ask: impl Fn(&CallerSource<'_>) -> T + Send + 'static,
) -> String {
    asked_with(repo, Some(json!("read")), ask)
}

fn asked_with<T: std::fmt::Debug>(
    repo: &Repo,
    access: Option<Value>,
    ask: impl Fn(&CallerSource<'_>) -> T + Send + 'static,
) -> String {
    let ask = move |host: &dyn Host| Ok(json!(format!("{:?}", ask(&CallerSource::new(host)))));
    let told = in_call(Some(repo), access, Box::new(ask)).unwrap();
    told.as_str().unwrap().to_string()
}

/// Every question that takes a revision, asked of `rev`.
fn every_question(source: &CallerSource<'_>, rev: &str) -> Vec<String> {
    vec![
        format!("{:?}", source.rev_parse(rev)),
        format!("{:?}", source.read_at(rev, "a.rs")),
        format!("{:?}", source.list_at(rev, "")),
        format!("{:?}", source.unified_diff(rev, "main", "a.rs")),
        format!("{:?}", source.unified_diff("main", rev, "a.rs")),
        format!("{:?}", source.history_at(rev, 7)),
        format!("{:?}", source.merge_base(rev, "main")),
        format!("{:?}", source.merge_base("main", rev)),
        format!("{:?}", source.is_reachable(rev)),
    ]
}

#[test]
fn a_call_for_somebody_else_is_told_of_no_commit_that_nothing_leads_to() {
    // A malformed entry says as much as a level does: somebody else asks.
    for access in [json!("read"), json!("sync"), Value::Null] {
        let repo = Repo::new();
        let refusal = |rev: &str| {
            let err = checked(Some(&repo), Some(access.clone()), rev).unwrap_err();
            let err = ExtensionError::from(err);
            assert_eq!(err.code, "acme.revision-missing", "{access}: {err}");
            assert_eq!(err.class, ErrorClass::NotFound, "{access}: {err}");
            assert!(err.message.contains(&format!("`{rev}`")), "{err}");
            assert!(err.message.contains("/src/demo"), "{err}");
            err.message.replace(rev, "REV")
        };
        assert_eq!(refusal("stash"), refusal("v9"), "{access}");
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
    checked(None, Some(json!("read")), "stash").unwrap();
}

#[test]
fn somebody_else_names_a_revision_only_by_a_name_or_an_id_and_steps_back() {
    for rev in [
        "main^{/on main}",
        ":/on main",
        "main^{commit}",
        "main^{tree}",
        "main^{}",
        "main^!",
        "main^@",
        "main^-",
        "main^-1",
        "main~x",
        "main@{1}",
        "main@{yesterday}",
        "main@{u}",
        "@{-1}",
        "main:a.rs",
        ":a.rs",
        "main..stash",
        "main...stash",
        "main~1..stash",
        "^main",
        "~1",
        "",
        "-x",
        "--all",
    ] {
        let refused = format!(
            "{:?}",
            rdm_kernel::Error::InvalidRevisionInput(rev.to_string())
        );
        let repo = Repo::new();
        let told = remotely(&repo, move |source| every_question(source, rev));
        let every = vec![format!("Err({refused})"); 9];
        assert_eq!(told, format!("{every:?}"), "{rev}");
        // The other side of a comparison may be asked about.
        let other = ["rev_parse main", &format!("is_reachable {}", on_main())];
        let mut calls = repo.calls.take();
        calls.retain(|call| !other.contains(&call.as_str()));
        // The port refuses an option itself.
        let option = rev.starts_with('-') && calls.iter().all(|call| call.ends_with(rev));
        assert!(option || calls.is_empty(), "{rev}: {calls:?}");
    }
}

#[test]
fn a_step_back_is_walked_from_the_commit_a_name_stands_for() {
    let repo = Repo::new();
    let told = remotely(&repo, |source| source.rev_parse("main~1"));
    assert_eq!(told, format!("Ok(Some({:?}))", before_main()));
    let [main, before] = [on_main(), before_main()];
    assert_eq!(
        repo.calls.take(),
        [
            "rev_parse main".to_string(),
            format!("is_reachable {main}"),
            format!("rev_parse {main}~1"),
        ]
    );
    let told = remotely(&repo, |source| source.read_at("main~1", "a.rs"));
    assert_eq!(
        told,
        format!("Ok({:?})", SourceEntry::Blob(b"before main".to_vec()))
    );
    assert_eq!(
        repo.calls.take().last(),
        Some(&format!("read_at {before} a.rs"))
    );
    remotely(&repo, |source| source.history_at("main~1", 7));
    assert_eq!(
        repo.calls.take().last(),
        Some(&format!("history_at {before} 7"))
    );
}

#[test]
fn a_hidden_start_and_a_missing_one_give_the_same_whatever_is_behind_them() {
    for rest in ["", "~1", "^", "^2~3"] {
        let told = |start: &str| {
            let repo = Repo::new();
            let rev = format!("{start}{rest}");
            let told = remotely(&repo, move |source| every_question(source, &rev));
            (told, repo.calls.take())
        };
        let (missing, _) = told("v9");
        for start in ["stash".to_string(), stashed()] {
            let (hidden, calls) = told(&start);
            assert_eq!(hidden, missing, "{start}{rest}");
            // Only what the start is, never what is behind it or in it.
            let [asked, reachable] = [
                format!("rev_parse {start}"),
                format!("is_reachable {}", stashed()),
            ];
            let hidden_calls: Vec<&String> = calls
                .iter()
                .filter(|call| call.contains(&start) || call.contains(&stashed()))
                .collect();
            assert_eq!(hidden_calls, [&asked, &reachable], "{start}{rest}");
        }
        assert!(missing.contains("RevMissing"), "{missing}");
        assert!(missing.contains("Ok(false)"), "{missing}");
    }
}

#[test]
fn a_revision_read_several_times_is_resolved_once() {
    let repo = Repo::new();
    remotely(&repo, |source| {
        for path in ["a.rs", "b.rs"] {
            source.read_at("main", path).unwrap();
            source.read_at("stash", path).unwrap();
        }
        let commit = source.rev_parse("main").unwrap().unwrap();
        assert!(source.is_reachable(&commit).unwrap());
        source.list_at(&commit, "").unwrap();
    });
    let main = on_main();
    assert_eq!(
        repo.calls.take(),
        [
            "rev_parse main".to_string(),
            format!("is_reachable {main}"),
            format!("read_at {main} a.rs"),
            "rev_parse stash".to_string(),
            format!("is_reachable {}", stashed()),
            format!("read_at {main} b.rs"),
            format!("list_at {main} "),
        ]
    );
}

#[test]
fn the_user_of_this_machine_asks_the_repository_itself() {
    let repo = Repo::new();
    let told = asked_with(&repo, None, |source| {
        let _ = source.rev_parse("stash^{/x}");
        let _ = source.read_at("stash^{/x}", "a.rs");
        let _ = source.list_at("stash^{/x}", "docs");
        let _ = source.unified_diff("stash^{/x}", ":/y", "a.rs");
        let _ = source.history_at("stash^{/x}", 7);
        let _ = source.merge_base("stash^{/x}", ":/y");
        let _ = source.is_reachable("stash^{/x}");
        let _ = source.read_object("id");
        (source.current_branch().unwrap(), source.location())
    });
    assert_eq!(told, r#"(Some("main"), Some("/src/demo"))"#);
    assert_eq!(
        repo.calls.take(),
        [
            "rev_parse stash^{/x}",
            "read_at stash^{/x} a.rs",
            "list_at stash^{/x} docs",
            "unified_diff stash^{/x} :/y a.rs",
            "history_at stash^{/x} 7",
            "merge_base stash^{/x} :/y",
            "is_reachable stash^{/x}",
            "read_object id",
            "current_branch",
        ]
    );
}

/// The one call that tells a hidden commit from a missing one, and only at the
/// command line.
#[test]
fn an_attached_source_answers_each_caller_by_the_rule() {
    let code = |access: Option<Value>| {
        let repo = Repo::new();
        let ask = |host: &dyn Host| {
            let source = attached(host).unwrap();
            let commit = resolve(&source, Some("stash"), "at").map_err(|err| KIT.revision(err))?;
            Ok(json!(commit))
        };
        let err = in_call(Some(&repo), access, Box::new(ask)).unwrap_err();
        ExtensionError::from(err).code
    };
    assert_eq!(code(None), "acme.revision-unreachable");
    assert_eq!(code(Some(json!("write"))), "acme.revision-missing");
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
