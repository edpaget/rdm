//! `rdm-measure history-index` over a small history: what it says it
//! measured. The tool checks each answer itself, and the times are nobody's
//! to expect.

mod measure_support;

use measure_support::{fails, ok, run};

#[test]
fn the_counts_are_the_ones_asked_for() {
    let args = ["history-index", "--commits", "400"];
    let out = ok(&run(
        &[&args[..], &["--documents", "60", "--updates", "3"]].concat()
    ));
    let first = out.lines().next().unwrap();
    let (commits, rest) = first.split_once(" (").unwrap();
    let (merges, rest) = rest.split_once(" merges), ").unwrap();
    assert_eq!(commits, "400 commits");
    assert_eq!(rest, "60 documents, 3 updates");
    assert!(merges.parse::<usize>().unwrap() > 0, "{first}");
}

#[test]
fn more_documents_than_commits_can_make_are_refused() {
    let out = run(&["history-index", "--commits", "5", "--documents", "5"]);
    let said = fails(&out);
    assert!(said.contains("--documents"), "{said}");
}
