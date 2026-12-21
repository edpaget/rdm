//! The `rdm:` link grammar over the kinds rdm stores, read through the
//! registry the extensions that declare them assemble.

mod support;

use std::ops::Range;

use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::link::*;
use support::kinds;

fn parse(uri: &str) -> Result<Link, LinkParseError> {
    parse_in(kinds(), uri)
}

fn extract_links(body: &str) -> (Vec<(Range<usize>, Link)>, Vec<LinkDiagnostic>) {
    extract_links_in(kinds(), body)
}

#[test]
fn parse_roadmap_item_ref() {
    let link = parse("rdm:roadmap/auth").unwrap();
    assert_eq!(link, Link::Doc(DocRef::new("roadmap", "auth")));
}

#[test]
fn parse_phase_item_ref_with_stem() {
    let link = parse("rdm:phase/auth/phase-1-design").unwrap();
    assert_eq!(link, Link::Doc(DocRef::new("phase", "auth/phase-1-design")));
}

#[test]
fn parse_review_item_ref() {
    let link = parse("rdm:review/fix-login").unwrap();
    assert_eq!(link, Link::Doc(DocRef::new("review", "fix-login")));
}

#[test]
fn display_round_trips_item_refs() {
    for uri in [
        "rdm:roadmap/auth",
        "rdm:phase/auth/phase-1-design",
        "rdm:review/fix-login",
    ] {
        let link = parse(uri).unwrap();
        assert_eq!(link.to_string(), uri);
        assert_eq!(parse(&link.to_string()).unwrap(), link);
    }
}

#[test]
fn parse_rejects_unknown_kind() {
    let err = parse("rdm:foo/bar").unwrap_err();
    assert!(matches!(err, LinkParseError::UnknownKind { .. }));
    // Every kind the registry declares, in its registration order.
    let known: Vec<&str> = kinds().kinds().map(|kind| kind.name()).collect();
    for kind in ["roadmap", "phase", "review"] {
        assert!(known.contains(&kind), "{known:?}");
    }
    assert_eq!(
        err.to_string(),
        format!(
            "unknown link kind 'foo' in 'rdm:foo/bar' — expected {}, or src",
            known.join(", ")
        )
    );
    let empty = parse_in(&KindRegistry::new(), "rdm:foo/bar").unwrap_err();
    assert_eq!(
        empty.to_string(),
        "unknown link kind 'foo' in 'rdm:foo/bar' — expected src"
    );
}

#[test]
fn parse_rejects_an_id_its_kind_does_not_bind() {
    for (uri, expected) in [
        ("rdm:roadmap/", "roadmap/<roadmap>"),
        ("rdm:roadmap/a/b", "roadmap/<roadmap>"),
        ("rdm:phase/auth", "phase/<roadmap>/<stem>"),
        ("rdm:phase/auth/", "phase/<roadmap>/<stem>"),
        ("rdm:review/a/b", "review/<review>"),
    ] {
        let err = parse(uri).unwrap_err();
        assert!(
            matches!(&err, LinkParseError::InvalidDocRef { expected: e, .. } if e == expected),
            "{uri}: {err:?}"
        );
        assert_eq!(
            err.to_string(),
            format!("invalid item reference in '{uri}': expected {expected}")
        );
    }
}

#[test]
fn every_registered_kind_is_linkable() {
    let registry = kinds();
    for kind in registry.kinds() {
        let id = kind
            .id_template()
            .split('/')
            .map(|_| "v")
            .collect::<Vec<_>>()
            .join("/");
        let uri = format!("rdm:{}/{id}", kind.name());
        let link = parse(&uri).unwrap();
        assert_eq!(
            link,
            Link::Doc(registry.doc_ref(kind.name(), &id).unwrap()),
            "{uri}"
        );
        assert_eq!(link.to_string(), uri);
    }
}

#[test]
fn a_numeric_phase_stem_stays_syntactic() {
    assert_eq!(
        parse("rdm:phase/a/2").unwrap(),
        Link::Doc(DocRef::new("phase", "a/2"))
    );
}

#[test]
fn extract_links_in_paragraph() {
    let body = "See [the auth roadmap](rdm:roadmap/auth) for details.";
    let (links, diagnostics) = extract_links(body);
    assert_eq!(links.len(), 1);
    assert!(diagnostics.is_empty());
    assert_eq!(links[0].1, Link::Doc(DocRef::new("roadmap", "auth")));
    assert_eq!(
        &body[links[0].0.clone()],
        "[the auth roadmap](rdm:roadmap/auth)"
    );
}

#[test]
fn extract_links_in_list_item() {
    let body = "- see [fix](rdm:review/fix-login)\n- other item\n";
    let (links, diagnostics) = extract_links(body);
    assert_eq!(links.len(), 1);
    assert!(diagnostics.is_empty());
    assert_eq!(links[0].1, Link::Doc(DocRef::new("review", "fix-login")));
}

#[test]
fn extract_links_in_table_cell() {
    let body = "| item | link |\n| --- | --- |\n| auth | [x](rdm:roadmap/auth) |\n";
    let (links, diagnostics) = extract_links(body);
    assert_eq!(links.len(), 1);
    assert!(diagnostics.is_empty());
}

#[test]
fn extract_links_in_review_comment_snippet() {
    let body =
        "Please also see [phase 1](rdm:phase/auth/phase-1-design) before merging.\n\nThanks!";
    let (links, diagnostics) = extract_links(body);
    assert_eq!(links.len(), 1);
    assert!(diagnostics.is_empty());
    assert_eq!(
        links[0].1,
        Link::Doc(DocRef::new("phase", "auth/phase-1-design"))
    );
}

#[test]
fn parse_change_still_not_linkable_and_names_commit_form() {
    let err = parse("rdm:change/abc1234").unwrap_err();
    assert!(matches!(err, LinkParseError::NotLinkable { .. }));
    assert_eq!(
        err.to_string(),
        "'rdm:change/abc1234' names a change/<sha> review target, not a linkable document — link the commit with rdm:src@<sha>, or code at it with rdm:src/<path>@<sha>"
    );
}
