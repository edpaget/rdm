//! The single-finding refuter call that the recorded corpora were built with.
//!
//! Every prompt in `tests/fixtures/refuter-agreement/corpus.jsonl` and in a
//! local refuter-precision corpus came from a refuter that judged one finding
//! and answered `refuted` with a confidence. The lane no longer makes that
//! call: it hands every claim of a unit to one refuter, which answers with a
//! verdict per claim. The replay tools still have to render the recorded call,
//! so its prompt, its schema and its confidence floor live here.
//!
//! A replay file stores the hash of each prompt and of the schema, and a
//! corpus item stores the hash of its prompt. Changing a byte here makes every
//! recorded item drift.

use crate::measure::jsjson::JsValue;

const NO_TARGET: &str = "(the target described in your working directory)";

const RECORDED_DEFERRAL: &str = "A finding may not be refuted on the grounds that it is documented, known, or already accepted as scope, when it contradicts the target's stated goal or recorded intent — a recorded deferral is evidence the defect is REAL, not evidence it is not. Refute only for genuine technical uncertainty: you cannot verify, from the actual code or plan, that the finding holds up. The default-to-refuted stance for uncertain findings is unchanged.";

const QUOTE_CLAUSE: &str = "This finding carries a `quote` — an excerpt the finder claims was copied verbatim out of the reviewed text. Confirm it appears EXACTLY, byte for byte, in that text. Set `quote_ok: false` if it does not (paraphrased, reflowed, drawn from somewhere else, or simply absent), otherwise `quote_ok: true`. `quote_ok` is INDEPENDENT of `refuted`: a real finding can carry a bad quote, and a refuted one can carry a perfect quote.";

const SCOPE_CLAUSE: [&str; 4] = [
    "The change under review implements an approved plan, which you already have (see the plan-read instruction above). Grade whether this finding is IN SCOPE of that plan — a second, independent question from whether it is refuted:",
    "1. Is the defect in code or behaviour the plan actually CHANGED — not merely touched, left in place, or moved? Judge where the DEFECT is, not where its evidence is. A defect in newly written or changed code is in scope even if the plan never enumerated it (a plan cannot anticipate every defect in its own diff), and it stays in scope when the proof sits in code the plan did not change: new behaviour with no test (shown by an unchanged test file), an untouched caller the change breaks or should have updated, or a file the change should also have edited. Evidence located outside the diff does not by itself make a finding out of scope. A genuinely pre-existing defect — already present before this change, in behaviour the plan did not change — is out of scope, even if the plan happens to touch nearby code.",
    "2. Does an ADEQUATE FIX stay within what the plan changed? A real, in-scope-by-locus defect whose only adequate remedy would add new surface outside the plan (a new flag, a new public API, a new mechanism) is still out of scope — the finding is real, but building that remedy is not this dispatch's job. Adding a missing test or editing an existing file the change missed is not new surface.",
    "Set `inScope: false` only when either half fails; omit it (or set `true`) when the finding is in scope. Being out of scope does NOT mean the finding is wrong — a deferred defect is still real, so never conflate `inScope: false` with `refuted: true`.",
];

/// The JSON Schema the recorded refuter answered to, as the exact text a
/// replay file's schema hash was taken over.
pub const VERDICT_SCHEMA: &str = r#"{"additionalProperties":false,"properties":{"confidence":{"maximum":100,"minimum":0,"type":"integer"},"correction":{"description":"Set this only when you reject the central claim of the finding but verified a narrower claim that is true: state that narrower claim and the evidence you checked for it. Omit it otherwise. It is recorded on the review and never holds the work back.","minLength":1,"type":"string"},"inScope":{"type":"boolean"},"lines_ok":{"type":"boolean"},"premise":{"additionalProperties":false,"properties":{"anchor":{"minLength":1,"type":"string"},"document":{"minLength":1,"type":"string"}},"required":["document","anchor"],"type":"object"},"quote_ok":{"type":"boolean"},"rationale":{"type":"string"},"refuted":{"type":"boolean"},"repeats":{"minLength":1,"type":"string"}},"required":["refuted","confidence"],"type":"object"}"#;

/// A finding below this confidence was dropped without a call when the corpora
/// were recorded; the replay samples those findings as a class of their own.
const CONFIDENCE_FLOOR: f64 = 70.0;

/// Whether the recorded lane dropped `finding` for its confidence. A finding
/// without one counts as 0.
pub fn below_floor(finding: &JsValue) -> bool {
    finding
        .get("confidence")
        .and_then(JsValue::as_f64)
        .unwrap_or(0.0)
        < CONFIDENCE_FLOOR
}

/// The prompt the recorded refuter was given for one finding.
///
/// `context` holds `target` and any of `sourceCommand`, `itemCommand`,
/// `planCommand`, `implementsCommand` and `roadmapCommand`; other keys are
/// ignored.
pub fn refute_prompt(mode: &str, dim: &JsValue, finding: &JsValue, context: &JsValue) -> String {
    let dim_key = dim
        .get("key")
        .map_or_else(|| "undefined".to_owned(), JsValue::js_string);
    let mut lines = vec![
        "You are a READ-ONLY refuter. Do not edit any files.".to_owned(),
        format!(
            "A prior reviewer raised this {dim_key} finding against {}:",
            target_block(mode, context)
        ),
        finding.stringify_pretty(),
        format!(
            "Start from the stance: this is NOT a real issue unless the {} proves otherwise. Read the actual cited location and its surrounding context before deciding.",
            if mode == "code" { "code" } else { "plan" }
        ),
        RECORDED_DEFERRAL.to_owned(),
    ];
    if text(finding, "quote").is_some_and(|q| !q.trim().is_empty()) {
        lines.push(QUOTE_CLAUSE.to_owned());
    }
    if mode == "plan"
        && let Some((start, end)) = line_span(finding)
    {
        lines.push(format!(
            "This finding carries a line span — lines {start}-{end} (`start_line`/`end_line`) — that the finder claims it copied from the line-numbered document under review. Read the document under review with its line numbers (the command above) and confirm those numbered lines exist and are the lines this finding is about. Set `lines_ok: false` if they are not (the wrong lines, past the end of the document, or numbers taken from another document such as the parent roadmap), otherwise `lines_ok: true`. `lines_ok` is INDEPENDENT of `refuted`: a real finding can carry a bad span, and a refuted one can carry a perfect span."
        ));
    }
    if mode == "code" && text(context, "planCommand").is_some_and(|c| !c.trim().is_empty()) {
        lines.extend(SCOPE_CLAUSE.map(str::to_owned));
    }
    lines.push(
        "Return JSON matching the VERDICT schema: refuted (boolean — true if the finding does not hold up), confidence (0-100 in your verdict), and rationale.".to_owned(),
    );
    lines.join("\n")
}

fn text<'a>(v: &'a JsValue, key: &str) -> Option<&'a str> {
    v.get(key).and_then(JsValue::as_str)
}

fn command<'a>(context: &'a JsValue, key: &str) -> Option<&'a str> {
    text(context, key).filter(|c| !c.is_empty())
}

/// What the refuter was told it is reviewing, and the commands it reads that
/// with.
fn target_block(mode: &str, context: &JsValue) -> String {
    let plan = mode == "plan";
    let mut lines = vec![command(context, "target").unwrap_or(NO_TARGET).to_owned()];
    if let Some(source) = command(context, "sourceCommand") {
        let (before, after) = if plan {
            (
                "VERIFY THE PINNED CHECKOUT YOURSELF. Run exactly this read-only command:",
                "A non-zero exit means the pinned checkout could not be verified — this may be drift since the plan was written, or it may be a bad pin/environment (a stale path, the wrong project, a stale rdm binary). Quote the command's stderr in a `blocking` finding and STOP; do not fall back to verifying against a different tree, and do not assert drift as the cause unless the stderr actually says so. On success, read every file this plan cites from the reported `path` at the reported `head` (e.g. `git -C <path> show <head>:<repo-relative-path>`) — never from your own working directory, and never an uncommitted file in that checkout.",
            )
        } else {
            (
                "RESOLVE THE CHANGE YOURSELF. Run exactly this read-only command and use what it reports:",
                "Then `cd` into the `path` it reports and review exactly the committed range `base..head` it reports (use `git log` / `git diff` there). Review nothing outside that range, and never review uncommitted work.",
            )
        };
        lines.push(before.to_owned());
        lines.push(format!("  {source}"));
        lines.push(after.to_owned());
    }
    for (key, intro) in [
        (
            "itemCommand",
            if plan {
                "READ THE DOCUMENT UNDER REVIEW YOURSELF — nothing has transcribed it for you. This command prints its body with a line number before every line; for an rdm item its acceptance criteria are in that body:"
            } else {
                "READ THE DOCUMENT UNDER REVIEW YOURSELF — nothing has transcribed it for you, and for an rdm item its acceptance criteria are in its `body`:"
            },
        ),
        (
            "planCommand",
            "The approved implementation plan this change implements is read the same way:",
        ),
        (
            "implementsCommand",
            "THE ITEM THIS PLAN IMPLEMENTS — read it yourself for its acceptance criteria. It is reference material and is NOT under review: raise nothing about its wording, scope or criteria.",
        ),
        (
            "roadmapCommand",
            "The PARENT ROADMAP — read it yourself when you need its recorded `## Intent` section:",
        ),
    ] {
        if let Some(cmd) = command(context, key) {
            lines.push(intro.to_owned());
            lines.push(format!("  {cmd}"));
        }
    }
    lines.join("\n")
}

/// The finding's `start_line`/`end_line`, when both are usable: whole numbers
/// from 1, the end not before the start. A missing end is the start.
fn line_span(finding: &JsValue) -> Option<(i64, i64)> {
    let line = |v: &JsValue| v.as_f64().and_then(crate::measure::jsnum::as_exact_i64);
    let start = finding
        .get("start_line")
        .and_then(line)
        .filter(|n| *n >= 1)?;
    let end = match finding.get("end_line") {
        None | Some(JsValue::Null) => start,
        Some(v) => line(v).filter(|n| *n >= start)?,
    };
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::refuter_agreement::corpus::sha256;

    /// A parsed literal.
    fn js(text: &str) -> JsValue {
        JsValue::parse(text).expect("a JSON literal")
    }

    /// The hashes are of what the review module's own `refutePrompt` and
    /// `VERDICT_SCHEMA` gave at 51b20979, the last commit that had them; the
    /// schema's keys are sorted, as a replay file hashes them.
    #[test]
    fn the_recorded_call_is_the_one_the_review_module_made() {
        let code = refute_prompt(
            "code",
            &js(r#"{"key":"tests"}"#),
            &js(
                r#"{"id":"f","concern":"tests","severity":"blocking","confidence":80,"location":"src/a.rs:1","what_fails":"it fails","quote":"let a = 1;"}"#,
            ),
            &js(
                r#"{"target":"phase/r/p","sourceCommand":"rdm review source --on phase/r/p","planCommand":"rdm plan show p"}"#,
            ),
        );
        let plan = refute_prompt(
            "plan",
            &js(r#"{"key":"specification"}"#),
            &js(
                r#"{"id":"f","concern":"specification","severity":"concern","confidence":80,"location":"Step 2","what_fails":"it fails","start_line":3,"end_line":5}"#,
            ),
            &js(
                r#"{"target":"plan/p","sourceCommand":"rdm review source --on phase/r/p","itemCommand":"rdm plan show p --numbered","implementsCommand":"rdm phase show p --roadmap r","roadmapCommand":"rdm roadmap show r"}"#,
            ),
        );
        for (what, text, recorded) in [
            (
                "a code finding with a quote, a pin and a plan",
                code.as_str(),
                "bee6076f5b199eede6b27c70c963e82ca0b2f755481a83d5f93a81527292b2ee",
            ),
            (
                "a plan finding with a line span, a pin, its item and its roadmap",
                plan.as_str(),
                "6d28ff03ce77ad4e27d0d5957fec98d823e0a0dc1cc63db1ed38d65248a8f001",
            ),
            (
                "the reply's schema",
                VERDICT_SCHEMA,
                "5f191df3db7c31ddae337c001b4157b04defb4889a683dce08c4d382efc9f904",
            ),
        ] {
            assert_eq!(sha256(text), recorded, "{what}:\n{text}");
        }
    }
}
