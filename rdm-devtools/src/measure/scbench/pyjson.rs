//! Reads the JSON SlopCodeBench writes. Python's `json` writes a non-finite
//! float as one of three bare literals, `Infinity`, `-Infinity` and `NaN`,
//! which are not JSON, so `serde_json` rejects the whole document (a delta
//! against a zero baseline in `checkpoint_results.jsonl` is one).
//!
//! [`from_str`] turns each literal into the JSON string spelling it before
//! parsing. A field nobody reads is then an ignored string; an `f64` field
//! that may hold one reads it back with [`number`] or [`optional_number`].

use std::borrow::Cow;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

/// Python's literals, each before any that is a part of it.
const LITERALS: [&str; 3] = ["-Infinity", "Infinity", "NaN"];

/// `text` with each of [`LITERALS`] outside a JSON string put in quotes;
/// borrowed when there is none.
fn quote_literals(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    let mut out = String::new();
    // `text[..copied]` is already in `out`.
    let (mut copied, mut i) = (0, 0);
    let mut in_string = false;
    while i < bytes.len() {
        match bytes[i] {
            // The escaped byte cannot end the string.
            b'\\' if in_string => i += 2,
            b'"' => {
                in_string = !in_string;
                i += 1;
            }
            _ if in_string => i += 1,
            _ => match LITERALS
                .iter()
                .find(|l| bytes[i..].starts_with(l.as_bytes()))
            {
                Some(literal) => {
                    out.push_str(&text[copied..i]);
                    out.push('"');
                    out.push_str(literal);
                    out.push('"');
                    i += literal.len();
                    copied = i;
                }
                None => i += 1,
            },
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

/// Parses `text` as JSON that may hold Python's non-finite literals.
///
/// # Errors
///
/// When `text` is malformed in any other way. The error's column counts two
/// more for each literal before it on its line.
pub(super) fn from_str<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    serde_json::from_str(&quote_literals(text))
}

/// A number, or the string [`from_str`] made of a non-finite one.
#[derive(Deserialize)]
#[serde(untagged, expecting = "expected a number")]
enum Number {
    Finite(f64),
    NonFinite(Literal),
}

#[derive(Deserialize)]
enum Literal {
    Infinity,
    #[serde(rename = "-Infinity")]
    NegInfinity,
    #[serde(rename = "NaN")]
    Nan,
}

impl From<Number> for f64 {
    fn from(n: Number) -> f64 {
        match n {
            Number::Finite(x) => x,
            Number::NonFinite(Literal::Infinity) => f64::INFINITY,
            Number::NonFinite(Literal::NegInfinity) => f64::NEG_INFINITY,
            Number::NonFinite(Literal::Nan) => f64::NAN,
        }
    }
}

/// A `deserialize_with` for an `f64` field that may be non-finite.
///
/// # Errors
///
/// When the value is neither a number nor one of the three literals.
pub(super) fn number<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Number::deserialize(d).map(f64::from)
}

/// [`number`] for an `Option<f64>` field, `None` for `null`. A field that
/// may be missing needs `#[serde(default)]` too.
///
/// # Errors
///
/// As [`number`].
pub(super) fn optional_number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(Option::<Number>::deserialize(d)?.map(f64::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct Row {
        #[serde(deserialize_with = "number")]
        x: f64,
        #[serde(default, deserialize_with = "optional_number")]
        y: Option<f64>,
    }

    fn row(text: &str) -> Row {
        from_str(text).expect(text)
    }

    #[test]
    fn each_literal_parses_to_its_value() {
        for (literal, want) in [
            ("Infinity", f64::INFINITY),
            ("-Infinity", f64::NEG_INFINITY),
            ("NaN", f64::NAN),
        ] {
            let same = |x: f64| x.to_bits() == want.to_bits() || (x.is_nan() && want.is_nan());
            assert!(same(row(&format!("{{\"x\": {literal}}}")).x), "{literal}");
            let r = row(&format!("{{\"x\":{literal},\"y\":{literal}}}"));
            assert!(same(r.x) && r.y.is_some_and(same), "{literal}: {r:?}");
            // In an array, nested, and where nothing reads it.
            let v: serde_json::Value =
                from_str(&format!("[1, {literal}, {{\"a\": [{literal}]}}]")).expect(literal);
            assert_eq!(
                v,
                serde_json::json!([1, literal, { "a": [literal] }]),
                "{literal}"
            );
            let r = row(&format!("{{\"unread\": {literal}, \"x\": 1.5}}"));
            assert_eq!((r.x, r.y), (1.5, None), "{literal}");
        }
        let r = row("{\"x\": -3, \"y\": null}");
        assert_eq!((r.x, r.y), (-3.0, None));
    }

    #[test]
    fn literals_inside_strings_are_untouched() {
        let text = r#"{"a": "NaN, -Infinity", "b\"": "x\\", "c": Infinity, "d": "é NaN"}"#;
        let v: serde_json::Value = from_str(text).expect("json");
        assert_eq!(
            v,
            serde_json::json!({
                "a": "NaN, -Infinity", "b\"": "x\\", "c": "Infinity", "d": "é NaN"
            })
        );
    }

    #[test]
    fn malformed_json_still_fails() {
        for text in [
            "{\"x\": Infinity",
            "{\"x\": 1",
            "{\"x\": NaNx}",
            "{\"x\": -NaN}",
            "{\"x\": \"NaN}",
            "{\"x\": \"a\\",
            "{not json",
        ] {
            assert!(from_str::<serde_json::Value>(text).is_err(), "{text}");
        }
        for text in ["{\"x\": \"many\"}", "{\"x\": null}", "{\"x\": true}"] {
            assert!(from_str::<Row>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn text_without_a_literal_is_borrowed() {
        for text in ["{\"x\": 1.5}", "{\"NaN\": \"Infinity\"}", ""] {
            assert!(matches!(quote_literals(text), Cow::Borrowed(t) if t == text));
        }
    }
}
