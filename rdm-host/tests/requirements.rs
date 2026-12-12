//! An extension registered under a name (`named_extension`) is held to it,
//! and a set of required extensions is checked against what registered
//! (`unmet_requirements`).

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    ErrorClass, Event, Extension, ExtensionError, ExtensionHost, Host, Manifest, RefusalReason,
    Unmet, UnmetRequirement, Verdict,
};
use serde_json::{Value, json};
use support::ScriptedExtension;

/// An extension `name` offering `<name>.run`.
fn ext(name: &str) -> ScriptedExtension {
    ScriptedExtension::new(name).op(&format!("{name}.run"), false, |_, _| Ok(json!(null)))
}

/// An extension that cannot describe itself, counting how often it was
/// asked — an executable extension is started to be asked.
struct Broken {
    asked: Arc<AtomicUsize>,
}

impl Broken {
    fn new() -> (Broken, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        (
            Broken {
                asked: Arc::clone(&asked),
            },
            asked,
        )
    }
}

impl Extension for Broken {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Err(ExtensionError::new(
            "host.executable-not-found",
            "it is gone",
            ErrorClass::NotFound,
        ))
    }

    fn call(&mut self, _: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        unreachable!("never registered")
    }

    fn event(&mut self, _: &Event, _: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        unreachable!("never registered")
    }
}

fn names(host: &ExtensionHost<'_>) -> Vec<String> {
    host.extensions().iter().map(|m| m.name.clone()).collect()
}

/// The reasons `name` was refused, in order.
fn refusals_of(host: &ExtensionHost<'_>, name: &str) -> Vec<RefusalReason> {
    host.refusals()
        .iter()
        .filter(|refusal| refusal.extension == name)
        .map(|refusal| refusal.reason.clone())
        .collect()
}

fn required(entries: &[(&str, &str)]) -> BTreeMap<String, VersionReq> {
    entries
        .iter()
        .map(|(name, range)| (name.to_string(), VersionReq::parse(range).unwrap()))
        .collect()
}

#[test]
fn a_named_extension_that_cannot_describe_itself_is_refused_under_its_name() {
    let kinds = support::kinds();
    let (broken, asked) = Broken::new();
    let host = ExtensionHost::builder(&kinds)
        .named_extension("acme", Box::new(broken))
        .extension(ext("user").requires("acme", "^1").boxed())
        .build();
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    match refusals_of(&host, "acme").as_slice() {
        [RefusalReason::ManifestFailed(err)] => {
            assert_eq!(err.code, "host.executable-not-found");
        }
        other => panic!("{other:?}"),
    }
    assert!(
        host.refusals()
            .iter()
            .all(|refusal| !refusal.extension.starts_with('#')),
        "{:?}",
        host.refusals()
    );
    assert_eq!(
        refusals_of(&host, "user"),
        [RefusalReason::RequirementRefused {
            name: "acme".to_string()
        }]
    );
    assert_eq!(names(&host), ["kernel"]);
}

#[test]
fn an_unnamed_extension_that_cannot_describe_itself_is_still_refused_by_position() {
    let kinds = support::kinds();
    let (broken, _) = Broken::new();
    let host = ExtensionHost::builder(&kinds)
        .extension(Box::new(broken))
        .build();
    assert!(matches!(
        refusals_of(&host, "#1").as_slice(),
        [RefusalReason::ManifestFailed(_)]
    ));
}

#[test]
fn a_named_extension_whose_manifest_names_another_is_refused() {
    let kinds = support::kinds();
    let host = ExtensionHost::builder(&kinds)
        .named_extension("acme", ext("other").boxed())
        .extension(ext("user").requires("acme", "^1").boxed())
        .extension(ext("acme").boxed())
        .build();
    let mismatch = RefusalReason::NameMismatch {
        expected: "acme".to_string(),
        found: "other".to_string(),
    };
    assert!(mismatch.to_string().contains("`acme`"), "{mismatch}");
    assert!(mismatch.to_string().contains("`other`"), "{mismatch}");
    assert_eq!(
        refusals_of(&host, "acme"),
        [mismatch, RefusalReason::DuplicateExtension],
        "the later `acme` is a duplicate of the refused one"
    );
    assert_eq!(
        refusals_of(&host, "user"),
        [RefusalReason::RequirementRefused {
            name: "acme".to_string()
        }]
    );
    assert!(refusals_of(&host, "other").is_empty());
    assert_eq!(names(&host), ["kernel"]);
    assert!(host.operation("other.run").is_none());
}

#[test]
fn a_named_extension_under_its_own_name_registers() {
    let kinds = support::kinds();
    let host = ExtensionHost::builder(&kinds)
        .named_extension("acme", ext("acme").boxed())
        .extension(ext("user").requires("acme", "^1").boxed())
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    assert_eq!(names(&host), ["kernel", "acme", "user"]);
}

#[test]
fn a_broken_named_extension_never_evicts_an_earlier_one_of_its_name() {
    let kinds = support::kinds();
    let (broken, asked) = Broken::new();
    let host = ExtensionHost::builder(&kinds)
        .extension(ext("tasks").boxed())
        .extension(ext("user").requires("tasks", "^1").boxed())
        .named_extension("tasks", Box::new(broken))
        .named_extension("kernel", ext("impostor").boxed())
        .build();
    assert_eq!(
        asked.load(Ordering::SeqCst),
        0,
        "a duplicate is refused without asking it for its manifest"
    );
    assert_eq!(names(&host), ["kernel", "tasks", "user"]);
    assert_eq!(
        refusals_of(&host, "tasks"),
        [RefusalReason::DuplicateExtension]
    );
    assert_eq!(
        refusals_of(&host, "kernel"),
        [RefusalReason::DuplicateExtension]
    );
    assert!(host.operation("tasks.run").is_some());
    assert!(host.operation("doc.list").is_some());
    assert!(
        host.unmet_requirements(&required(&[("tasks", "^1")]))
            .is_empty()
    );
}

#[test]
fn unmet_requirements_says_why_each_is_unmet() {
    let kinds = support::kinds();
    let (broken, _) = Broken::new();
    let host = ExtensionHost::builder(&kinds)
        .extension(ext("builtin").version("1.4.0").boxed())
        .named_extension("named", ext("named").version("2.1.0").boxed())
        .named_extension("gone", Box::new(broken))
        .named_extension("old", ext("old").version("1.0.0").boxed())
        .build();

    let wanted = required(&[
        ("absent", "^1"),
        ("builtin", "^1.2"),
        ("gone", "^1"),
        ("named", ">=2"),
        ("old", "^2"),
    ]);
    let unmet = host.unmet_requirements(&wanted);
    let reasons: Vec<(&str, &Unmet)> = unmet
        .iter()
        .map(|unmet| (unmet.name.as_str(), &unmet.reason))
        .collect();
    assert_eq!(reasons.len(), 3, "{unmet:?}");
    assert_eq!(reasons[0], ("absent", &Unmet::Absent));
    assert!(
        matches!(
            reasons[1],
            ("gone", Unmet::Refused(RefusalReason::ManifestFailed(_)))
        ),
        "{unmet:?}"
    );
    assert_eq!(
        reasons[2],
        (
            "old",
            &Unmet::OutOfRange {
                found: Version::new(1, 0, 0)
            }
        )
    );
    assert_eq!(unmet[2].range, VersionReq::parse("^2").unwrap());

    let messages: Vec<String> = unmet.iter().map(UnmetRequirement::to_string).collect();
    assert!(messages[0].contains("`absent`"), "{messages:?}");
    assert!(messages[2].contains("1.0.0"), "{messages:?}");
    assert!(messages[2].contains("^2"), "{messages:?}");

    let json = serde_json::to_value(&unmet).unwrap();
    assert_eq!(json[0]["name"], "absent");
    assert_eq!(json[0]["range"], "^1");
    assert_eq!(json[0]["reason"]["state"], "absent");
    assert_eq!(json[1]["reason"]["state"], "refused");
    assert_eq!(json[1]["reason"]["reason"], "manifest-failed");
    assert_eq!(json[2]["reason"]["state"], "out-of-range");
    assert_eq!(json[2]["reason"]["found"], "1.0.0");

    assert!(
        host.unmet_requirements(&required(&[("builtin", "^1"), ("named", "^2")]))
            .is_empty()
    );
    assert!(host.unmet_requirements(&BTreeMap::new()).is_empty());
}
