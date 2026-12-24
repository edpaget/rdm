//! Recovering the finding and the review unit from a recorded refuter prompt.
//!
//! The recorded prompt ([`super::recorded::refute_prompt`]) opens with:
//!
//! ```text
//! You are a READ-ONLY refuter. Do not edit any files.
//! A prior reviewer raised this <dim> finding against <target>:
//! <JSON.stringify(finding, null, 2)>
//! Start from the stance: ...
//! ```
//!
//! `<target>` is inline and may itself be pretty-printed JSON (the
//! `--implementation-plan` target), so "the first `{`" finds the target. The
//! finding is instead the brace-matched object that starts a line and closes
//! immediately before the `Start from the stance:` sentinel.
//!
//! Byte offsets are used throughout; every delimiter is ASCII, so they agree
//! with the JavaScript UTF-16 offsets the original used. Plausibility lengths
//! are measured in UTF-16 units, as in JavaScript.

use crate::measure::jsjson::{JsValue, js_len};

/// The sentinel line that follows the finding JSON.
pub const SENTINEL: &str = "\nStart from the stance:";
/// The fixed header marker before the dimension key.
pub const HEADER_MARKER: &str = "A prior reviewer raised this ";
/// The separator between the dimension key and the target.
pub const FINDING_AGAINST: &str = " finding against ";
/// A candidate unit identity longer than this (UTF-16 units) is rejected.
pub const MAX_UNIT_IDENT_LENGTH: usize = 200;

/// Forward brace-match from `start` (which must index a `{`), honouring JSON
/// string literals and escapes. Returns the matching `}`'s index.
pub fn match_brace(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth: i64 = 0;
    let mut in_string = false;
    let mut escaped = false;
    for (i, &ch) in bytes.iter().enumerate().skip(start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == b'\\' {
                escaped = true;
            } else if ch == b'"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The finding object's `(open, close)` brace indices in a refuter prompt.
pub fn locate_finding_span(prompt: &str) -> Option<(usize, usize)> {
    let sentinel_at = prompt.find(SENTINEL)?;
    let close_at = sentinel_at.checked_sub(1)?;
    let bytes = prompt.as_bytes();
    if bytes.get(close_at) != Some(&b'}') {
        return None;
    }
    for i in 0..=close_at {
        if bytes[i] != b'{' || (i != 0 && bytes[i - 1] != b'\n') {
            continue;
        }
        if match_brace(prompt, i) != Some(close_at) {
            continue;
        }
        if matches!(
            JsValue::parse(&prompt[i..=close_at]),
            Ok(JsValue::Object(_))
        ) {
            return Some((i, close_at));
        }
    }
    None
}

/// The finding embedded in a refuter prompt, in its original key order.
pub fn extract_finding(prompt: &str) -> Option<JsValue> {
    let (start, end) = locate_finding_span(prompt)?;
    JsValue::parse(&prompt[start..=end]).ok()
}

/// A candidate unit identity, or `None` when it is empty, carries raw JSON
/// structure (`{` or `"` — the JSON-target shape) or is implausibly long.
/// The one unit-identity rule every instrument shares.
pub fn unit_ident(candidate: &str) -> Option<String> {
    if candidate.is_empty()
        || candidate.contains(['{', '"'])
        || js_len(candidate) > MAX_UNIT_IDENT_LENGTH
    {
        return None;
    }
    Some(candidate.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refute_prompt(dim: &str, target: &str, finding: &str) -> String {
        format!(
            "You are a READ-ONLY refuter. Do not edit any files.\nA prior reviewer raised this {dim} finding against {target}:\n{finding}\nStart from the stance: this is NOT a real issue."
        )
    }

    #[test]
    fn finding_extraction_requires_sentinel_anchor() {
        let finding = "{\n  \"id\": \"f-1\",\n  \"severity\": \"blocking\"\n}";
        // A braced, multi-line JSON target precedes the finding.
        let target = "the plan {\n  \"steps\": {\"a\": 1}\n}";
        let prompt = refute_prompt("coherence", target, finding);
        let got = extract_finding(&prompt).unwrap_or(JsValue::Null);
        assert_eq!(got.get("id").and_then(JsValue::as_str), Some("f-1"));
        assert_eq!(
            got.get("severity").and_then(JsValue::as_str),
            Some("blocking")
        );
        // Without the sentinel line nothing is recovered.
        let broken = prompt.replace("\nStart from the stance:", "\nNEVER MATCHES THIS SENTINEL:");
        assert_eq!(extract_finding(&broken), None);
        // A finding whose close does not immediately precede the sentinel is
        // not recovered either.
        let gap = prompt.replace("}\nStart from", "}\n\nStart from");
        assert_eq!(extract_finding(&gap), None);
    }

    #[test]
    fn json_target_is_not_a_unit_identity() {
        assert_eq!(unit_ident("{"), None);
        assert_eq!(unit_ident("a \"quoted\" plan"), None);
        assert_eq!(unit_ident(""), None);
        assert_eq!(unit_ident(&"x".repeat(201)), None);
        assert_eq!(unit_ident(&"x".repeat(200)).map(|s| s.len()), Some(200));
    }
}
