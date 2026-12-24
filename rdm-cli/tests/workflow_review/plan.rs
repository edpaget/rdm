//! The outcome of a plan review and what is written for it.

use serde_json::{Value, json};

use crate::support::{Js, merge, run_real};

/// A plan survivor of `kind` that ended as `disposition`, plus `extra`.
fn graded(kind: &str, disposition: &str, extra: Value) -> Value {
    let base = json!({ "id": "f", "kind": kind, "disposition": disposition, "found": "seen",
                       "what_fails": "ambiguous step" });
    merge(&[base, extra])
}

/// A confirmed violation of rule `L-1` of `docs/layers.md`, of `kind`.
fn broken(kind: Value) -> Value {
    let rule =
        json!({ "source": "docs/layers.md", "anchor": "L-1", "text": "Never.", "kind": kind });
    graded("violation", "confirmed", json!({ "rule": rule }))
}

/// What a plan review's survivors, and the rules of the rounds before, come to;
/// and for an escalation, what the person is asked to decide.
#[test]
fn classify_plan_outcome() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let none = || json!({ "confirmed": [], "disputed": [] });
        let again = json!({ "confirmed": ["docs/layers.md#L-1"], "disputed": [] });
        let disputed = json!({ "confirmed": [], "disputed": ["docs/layers.md#L-1"] });
        let other = json!({ "confirmed": ["docs/layers.md#L-2"], "disputed": ["docs/x.md#L-1"] });
        let defect = graded("defect", "confirmed", json!({}));
        let intent = graded("defect", "confirmed", json!({ "contradictsIntent": true }));
        let dropped_intent = graded(
            "defect",
            "could-not-run",
            json!({ "contradictsIntent": true }),
        );
        let unchecked = graded("violation", "could-not-run", json!({ "id": "dead" }));
        let architecture = broken(json!("architecture"));
        let cases = [
            (json!([]), none(), "reviewed", ""),
            (
                json!([graded("observation", "observation", json!({}))]),
                none(),
                "reviewed",
                "",
            ),
            (json!([defect]), none(), "rework", ""),
            (
                json!([graded("structural", "confirmed", json!({}))]),
                again.clone(),
                "rework",
                "",
            ),
            (
                json!([intent]),
                none(),
                "escalated",
                "f contradicts the recorded Intent",
            ),
            (
                json!([defect, intent]),
                none(),
                "escalated",
                "f contradicts the recorded Intent",
            ),
            (json!([architecture]), none(), "rework", ""),
            (json!([architecture]), Value::Null, "rework", ""),
            (json!([architecture]), other, "rework", ""),
            (
                json!([architecture]),
                again.clone(),
                "escalated",
                "f breaks docs/layers.md#L-1 again",
            ),
            (
                json!([architecture]),
                disputed.clone(),
                "escalated",
                "f breaks docs/layers.md#L-1, which the planner disputes",
            ),
            (
                json!([broken(json!("practice"))]),
                again.clone(),
                "rework",
                "",
            ),
            (json!([broken(json!("practice"))]), disputed, "rework", ""),
            (json!([broken(Value::Null)]), again, "rework", ""),
            (
                json!([unchecked]),
                none(),
                "escalated",
                "nobody could check dead: seen",
            ),
            (
                json!([defect, unchecked]),
                none(),
                "rework",
                "nobody could check dead: seen",
            ),
            (
                json!([defect, dropped_intent]),
                none(),
                "rework",
                "nobody could check f: seen",
            ),
        ];
        for (survivors, prior, outcome, reason) in cases {
            check_eq!(
                js.call(
                    "classifyPlanOutcome",
                    vec![survivors.clone(), prior.clone()]
                )?,
                json!(outcome),
                "{survivors} after {prior}"
            );
            check_eq!(
                js.call(
                    "planEscalationReason",
                    vec![survivors.clone(), prior.clone()]
                )?,
                json!(reason),
                "{survivors} after {prior}"
            );
        }
        Ok(())
    });
}

#[test]
fn per_unit_independent_outcomes() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let units = [
            ("roadmap-body", json!([]), "reviewed"),
            (
                "phase-A",
                json!([graded("defect", "confirmed", json!({}))]),
                "rework",
            ),
            ("phase-B", json!([]), "reviewed"),
            (
                "phase-C",
                json!([graded("observation", "observation", json!({}))]),
                "reviewed",
            ),
        ];
        for (id, survivors, want) in units {
            let outcome = js.call("classifyPlanOutcome", vec![survivors])?;
            check_eq!(outcome, json!(want), "{id} gets its own outcome");
            let gate = js.call("gateFor", vec![json!("plan"), outcome])?;
            check_eq!(
                gate.get("status"),
                Some(&json!(null)),
                "{id}: a plan outcome persists no status"
            );
        }
        Ok(())
    });
}

#[test]
fn implementation_plan_outcome_writes_nothing() {
    run_real(|lib| {
        let mut js = Js::open(lib)?;
        let outcome = js.call(
            "classifyPlanOutcome",
            vec![json!([graded("defect", "confirmed", json!({}))])],
        )?;
        let gate = js.call("gateFor", vec![json!("plan"), outcome])?;
        check_eq!(
            gate.get("status"),
            Some(&json!(null)),
            "no status is persisted"
        );
        check_eq!(
            gate["writesCompletion"],
            json!(false),
            "no completion directive is written"
        );
        Ok(())
    });
}
