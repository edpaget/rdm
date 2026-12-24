//! A pull beside other `rdm` processes. A real `rdm remote pull` is parked at
//! `RDM_HARNESS_PULL_BARRIER`, holding the tree lock with everything checked
//! and nothing changed yet; whoever writes, commits or discards meanwhile
//! waits for it, and once it goes on both results are there.

use std::fs;
use std::time::Duration;

use crate::support::{EXIT_DEADLINE, Finished, Plan, Proc, must, real_bin};
use crate::workflow_support::Failure;

const PULL_BARRIER: &str = "RDM_HARNESS_PULL_BARRIER";
const FLUSH_BARRIER: &str = "RDM_HARNESS_FLUSH_BARRIER";
const PULLED: &str = "projects/demo/tasks/pulled.md";

fn create(slug: &str) -> [&str; 9] {
    [
        "task",
        "create",
        slug,
        "--title",
        slug,
        "--body",
        "Body.",
        "--no-edit",
        "--project=demo",
    ]
}

fn retitle<'a>(slug: &'a str, title: &'a str) -> [&'a str; 7] {
    [
        "task",
        "update",
        slug,
        "--title",
        title,
        "--no-edit",
        "--project=demo",
    ]
}

/// A plan repo whose remote has a new title for the task `pulled`.
fn behind() -> Plan {
    let plan = Plan::seeded(&real_bin(), "demo", &[&create("pulled"), &create("mine")]);
    let bare = plan.dir.path().join("bare.git");
    let bare = bare.to_str().unwrap();
    let root = plan.root.to_str().unwrap();
    plan.git(&["clone", "--quiet", "--bare", root, bare]);
    plan.git(&["remote", "add", "origin", bare]);
    let other = plan.dir.path().join("other");
    plan.git(&["clone", "--quiet", bare, other.to_str().unwrap()]);
    let text = fs::read_to_string(other.join(PULLED)).unwrap();
    let text = text.replacen("title: pulled", "title: Theirs", 1);
    fs::write(other.join(PULLED), text).unwrap();
    for args in [
        &["commit", "--quiet", "-am", "theirs"] as &[&str],
        &["push", "--quiet", "origin", "HEAD"],
    ] {
        must(plan.sandbox.git(&other, args).map_err(Failure::from));
    }
    plan
}

fn title(plan: &Plan, slug: &str) -> String {
    plan.task("demo", slug)["title"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Parks a pull, has `start` start another command, and lets the pull go on
/// once that has been seen to wait. The answer is how the command ended.
fn during_a_pull(plan: &Plan, start: impl FnOnce() -> Proc) -> Finished {
    let head = plan.head();
    let pull = plan.cmd(Some("puller"), &["remote", "pull", "origin"]);
    let pull = must(plan.park(PULL_BARRIER, "pull", pull));
    let mut waiter = start();
    // It cannot end before the lock is free, however slow this machine is.
    std::thread::sleep(Duration::from_millis(700));
    if must(waiter.try_status()).is_some() {
        let ended = must(waiter.wait_bounded(EXIT_DEADLINE));
        panic!("it did not wait for the pull: {}", ended.describe());
    }
    assert_eq!(plan.head(), head, "nothing has changed yet");
    assert_eq!(title(plan, "pulled"), "pulled");

    let pulled = must(pull.release_and_finish());
    assert!(pulled.success(), "{}", pulled.describe());
    let ended = must(waiter.wait_bounded(EXIT_DEADLINE));
    assert_eq!(title(plan, "pulled"), "Theirs");
    let upstream = plan.git(&["rev-parse", "origin/main"]);
    plan.git(&["merge-base", "--is-ancestor", upstream.trim(), "HEAD"]);
    ended
}

#[test]
fn a_write_waits_for_a_pull_being_applied() {
    let plan = behind();
    let ended = during_a_pull(&plan, || {
        let cmd = plan.cmd(Some("writer"), &retitle("mine", "Mine"));
        must(plan.spawn("write", cmd))
    });
    assert!(ended.success(), "{}", ended.describe());
    assert_eq!(title(&plan, "mine"), "Mine");
    assert_eq!(plan.porcelain().trim(), "M projects/demo/tasks/mine.md");
    plan.ok(Some("writer"), &["commit", "-m", "mine"]);
    assert_eq!(plan.porcelain(), "");
    assert_eq!(title(&plan, "pulled"), "Theirs");
}

/// It read the document before the pull replaced it.
#[test]
fn a_write_of_a_pulled_document_that_waited_is_refused() {
    let plan = behind();
    let ended = during_a_pull(&plan, || {
        let cmd = plan.cmd(Some("writer"), &retitle("pulled", "Mine"));
        let parked = must(plan.park(FLUSH_BARRIER, "write", cmd));
        must(parked.release());
        parked.proc
    });
    assert!(!ended.success(), "{}", ended.describe());
    assert!(ended.stderr.contains("task/pulled"), "{}", ended.describe());
    assert_eq!(plan.porcelain(), "");
}

#[test]
fn a_commit_waits_for_a_pull_being_applied() {
    let plan = behind();
    plan.ok(Some("committer"), &retitle("mine", "Mine"));
    let ended = during_a_pull(&plan, || {
        let cmd = plan.cmd(Some("committer"), &["commit", "-m", "mine"]);
        must(plan.spawn("commit", cmd))
    });
    assert!(ended.success(), "{}", ended.describe());
    let files = plan.commit_files("HEAD");
    assert_eq!(
        files.into_iter().collect::<Vec<_>>(),
        ["projects/demo/tasks/mine.md"]
    );
    let pulled = plan.git(&["rev-parse", "origin/main"]);
    assert_eq!(plan.git(&["rev-parse", "HEAD~1"]), pulled);
    assert_eq!(plan.porcelain(), "");
    assert_eq!(title(&plan, "mine"), "Mine");
}

#[test]
fn a_discard_waits_for_a_pull_being_applied() {
    let plan = behind();
    plan.ok(Some("discarder"), &retitle("mine", "Mine"));
    plan.ok(Some("bystander"), &create("other"));
    let ended = during_a_pull(&plan, || {
        let cmd = plan.cmd(Some("discarder"), &["discard", "--force"]);
        must(plan.spawn("discard", cmd))
    });
    assert!(ended.success(), "{}", ended.describe());
    assert_eq!(title(&plan, "mine"), "mine");
    assert_eq!(plan.porcelain().trim(), "?? projects/demo/tasks/other.md");
}
