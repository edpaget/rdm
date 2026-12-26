//! The JSON that editors, scripts and other programs read from `rdm`: what 38
//! commands print with `--format json`.
//!
//! Unlike the other families, these commands run in one fixed order against
//! one plan repo, because the later ones depend on what the earlier ones
//! wrote. [`capture`] runs them, [`Redactor`] masks what they printed, and
//! each command has a snapshot of its stdout alone. `json/README.md` lists the
//! commands and what is masked.

mod capture;
mod contract;

use std::collections::BTreeMap;

use regex::Regex;
use serde_json::Value;

use self::capture::capture;
use crate::harness::{Masks, compare};
use crate::redact::Redactor;

/// A fresh capture, redacted, plus the temp-root forms it redacted.
fn redacted_capture() -> (BTreeMap<String, String>, Vec<String>) {
    let cap = capture().unwrap_or_else(|f| panic!("{f}"));
    let redactor = Redactor::for_root(cap.fixture.dir.path());
    (redactor.redact_all(&cap.raw), redactor.roots().to_vec())
}

fn bare_digest() -> Regex {
    Regex::new(r#""[0-9a-f]{64}""#).expect("valid pattern")
}

#[test]
fn every_command_prints_its_snapshot() {
    let (captured, _) = redacted_capture();
    let texts: Vec<(&str, String)> = captured
        .iter()
        .map(|(name, stdout)| (name.as_str(), format!("--- stdout\n{stdout}")))
        .collect();
    let differing = compare("json", &Masks::default(), &texts);
    assert!(
        differing.is_empty(),
        "{} of {} commands differ from their snapshots:\n  {}",
        differing.len(),
        texts.len(),
        differing.join("\n  "),
    );
}

#[test]
fn same_day_captures_are_identical_and_leak_no_temp_path() {
    let (first, first_roots) = redacted_capture();
    let (second, second_roots) = redacted_capture();
    assert_eq!(
        first, second,
        "two independent same-day captures differ after redaction"
    );
    for (name, text) in first.iter().chain(&second) {
        for root in first_roots.iter().chain(&second_roots) {
            assert!(
                !text.contains(root.as_str()),
                "{name} leaks the temp root {root}"
            );
        }
    }
}

#[test]
fn digest_fields_are_redacted_not_frozen() {
    let cap = capture().unwrap_or_else(|f| panic!("{f}"));
    let raw: Value = serde_json::from_str(&cap.raw["phase-show"]).expect("phase-show is JSON");
    let digest = raw["estimate_snapshot"].as_str().unwrap_or_default();
    assert!(
        digest.len() == 64
            && digest
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
        "phase-show carries a 64-hex estimate_snapshot before redaction: {raw}"
    );
    let redactor = Redactor::for_root(cap.fixture.dir.path());
    let redacted: Value =
        serde_json::from_str(&redactor.redact(&cap.raw["phase-show"])).expect("still JSON");
    assert_eq!(redacted["estimate_snapshot"], "<SNAPSHOT>");
    let bare = bare_digest();
    for (name, text) in &redactor.redact_all(&cap.raw) {
        assert!(
            !bare.is_match(text),
            "{name} holds a bare 64-hex value that should have been redacted"
        );
    }
}

#[test]
fn guidance_citation_and_tour_goldens_name_the_code_repo_commits() {
    let cap = capture().unwrap_or_else(|f| panic!("{f}"));
    let code = cap.fixture.code().unwrap_or_else(|f| panic!("{f}"));
    let commit = |rev: &str| {
        let sha = cap.fixture.sandbox.git(code, &["rev-parse", rev]);
        sha.unwrap_or_else(|f| panic!("{f}")).trim().to_string()
    };
    // The tour's commit is made after the others are captured, and the last one
    // after the tour.
    let head = commit("HEAD~2");
    let tour: Value = serde_json::from_str(&cap.raw["tour"]).expect("JSON");
    assert_eq!(tour["base"], head);
    assert_eq!(tour["head"], commit("HEAD~1"));
    let units: Value = serde_json::from_str(&cap.raw["guidance-units"]).expect("JSON");
    assert_eq!(units["revision"], commit("HEAD"));
    for name in [
        "guidance-list",
        "guidance-show",
        "citation-to",
        "citation-from",
        "citation-list",
    ] {
        let raw: Value = serde_json::from_str(&cap.raw[name]).expect("JSON");
        assert_eq!(raw["revision"], head, "{name}");
    }
}

#[test]
fn redactor_redacts_a_planted_digest_and_every_volatile_field() {
    let root = tempfile::TempDir::new().expect("tempdir");
    let r = Redactor::for_root(root.path());
    let planted = format!(
        "{{\n  \"root\": \"{}/plan\",\n  \"estimate_snapshot\": \"{}\",\n  \"created\": \"2026-01-02\",\n  \"submitted\": \"2026-01-02T03:04:05.678Z\",\n  \"commit\": \"abc1234\",\n  \"id\": \"2026-01-02-0304-abcd\",\n  \"comments\": [{{ \"id\": 1 }}]\n}}\n",
        root.path().display(),
        "0123456789abcdef".repeat(4)
    );
    let out: Value = serde_json::from_str(&r.redact(&planted)).expect("JSON");
    assert_eq!(out["root"], "<TMPDIR>/plan");
    assert_eq!(out["estimate_snapshot"], "<SNAPSHOT>");
    assert_eq!(out["created"], "<DATE>");
    assert_eq!(out["submitted"], "<DATETIME>");
    assert_eq!(out["commit"], "<SHA>");
    assert_eq!(out["id"], "<REVIEW-ID>");
    assert_eq!(out["comments"][0]["id"], 1, "comment ids are untouched");
}
