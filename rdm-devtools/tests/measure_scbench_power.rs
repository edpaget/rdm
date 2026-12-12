//! `rdm-measure scbench power`: the dry-run projection of the problems and
//! seeds a paired slope or token difference needs at 80% power. It reads no
//! run; every assertion reads its JSON or its error.

mod measure_support;

use measure_support::{fails, json, ok, run};

#[test]
fn power_projects_problems_and_seeds_for_a_slope_and_a_token_difference() {
    let out = json(&ok(&run(&[
        "scbench",
        "power",
        "--effect",
        "0.1",
        "--variance",
        "0.02",
        "--seed-variance",
        "0.04",
        "--token-difference",
        "100000",
        "--token-variance",
        "4e10",
        "--token-seed-variance",
        "8e10",
        "--seeds",
        "1,2,4",
        "--format",
        "json",
    ])));
    assert_eq!(out["alpha"], 0.05);
    assert_eq!(out["power"], 0.8);
    let rows = |target: &str| -> Vec<(u64, u64, u64)> {
        out[target]["by_seeds"]
            .as_array()
            .expect("by_seeds")
            .iter()
            .map(|r| {
                let n = |k: &str| r[k].as_u64().expect(k);
                (n("seeds"), n("problems"), n("units_per_arm"))
            })
            .collect()
    };
    assert_eq!(rows("slope"), [(1, 48, 48), (2, 32, 64), (4, 24, 96)]);
    assert_eq!(rows("tokens"), [(1, 95, 95), (2, 63, 126), (4, 48, 192)]);
    assert_eq!(out["slope"]["between_problem_variance"], 0.02);

    // Without seed noise, seeds buy nothing; the default seed counts.
    let flat = json(&ok(&run(&[
        "scbench",
        "power",
        "--effect",
        "0.1",
        "--variance",
        "0.04",
        "--format",
        "json",
    ])));
    let problems: Vec<u64> = flat["slope"]["by_seeds"]
        .as_array()
        .expect("by_seeds")
        .iter()
        .map(|r| r["problems"].as_u64().expect("problems"))
        .collect();
    assert_eq!(problems, [32, 32, 32, 32]);
    assert_eq!(flat["tokens"], serde_json::Value::Null);

    let md = ok(&run(&[
        "scbench",
        "power",
        "--effect",
        "0.1",
        "--variance",
        "0.04",
    ]));
    assert!(md.contains("| 1 | 32 | 32 |"), "{md}");

    let err = fails(&run(&[
        "scbench",
        "power",
        "--effect",
        "0",
        "--variance",
        "1",
    ]));
    assert!(err.contains("--effect: must be positive"), "{err}");
    let err = fails(&run(&["scbench", "power", "--effect", "0.1"]));
    assert!(err.contains("--variance"), "{err}");
}
