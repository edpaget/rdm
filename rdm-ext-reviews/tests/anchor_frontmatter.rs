//! A review comment's anchor read and written through the kernel's YAML
//! frontmatter reader and writer: a bare word stays a string, and an
//! anchor this build does not recognise keeps every key and value.

use rdm_core::kernel::frontmatter::{from_frontmatter as from_str, to_string};
use rdm_ext_reviews::model::Anchor;
use serde_json::json;

/// Scalars the old writer left bare and the old reader gave back as
/// strings, though a YAML 1.1 reader takes them for booleans or numbers
/// and a YAML 1.2 one for numbers too: a radix prefix in capitals under
/// each sign, a signed `.nan` in each casing, and a float too large to
/// hold under each sign and exponent letter.
const BARE_WORDS: [&str; 38] = [
    "yes", "Yes", "no", "on", "off", "y", "n", "Y", "N", "0755", "-007", "1_000", "0xFF_FF",
    "0X1F", "0XFF", "0Xff", "0X0", "+0X1F", "-0X1F", "0O17", "0O0", "+0O17", "-0O17", "0B101",
    "0B0", "+0B101", "-0B101", "+.nan", "-.nan", "+.NaN", "-.NaN", "+.NAN", "-.NAN", "1e999",
    "1E999", "+1e999", "-1e309", "1.5e999",
];

#[test]
fn a_bare_word_stays_a_string_in_an_anchor() {
    for word in BARE_WORDS {
        let yaml =
            format!("anchor_type: text-quote\nquote: {word}\nprefix: {word}\nsuffix: {word}\n");
        assert_eq!(
            from_str::<Anchor>(&yaml).unwrap(),
            Anchor::TextQuote {
                quote: word.to_string(),
                prefix: word.to_string(),
                suffix: word.to_string(),
            }
        );
    }
}

#[test]
fn a_bare_word_reads_back_as_the_writer_wrote_it() {
    for word in BARE_WORDS {
        let anchor = Anchor::TextQuote {
            quote: word.to_string(),
            prefix: word.to_string(),
            suffix: word.to_string(),
        };
        let written = to_string(&anchor).unwrap();
        assert_eq!(from_str::<Anchor>(&written).unwrap(), anchor);
    }
}

#[test]
fn an_unrecognised_anchor_with_awkward_keys_and_values_reads_back_as_written() {
    let raw = json!({
        "anchor_type": "heading-path",
        "yes": "yes",
        "null": "null",
        "1": "1",
        "": "",
        "a: b": "a: b",
        "list": ["yes", "null", "1", "", "a: b", 1, null, true],
    });
    let anchor = Anchor::Unknown {
        anchor_type: "heading-path".to_string(),
        raw: raw.clone(),
    };

    let text = to_string(&anchor).unwrap();
    assert_eq!(
        text,
        r#""": ""
"1": "1"
"a: b": "a: b"
anchor_type: heading-path
list:
- yes
- "null"
- "1"
- ""
- "a: b"
- 1
- null
- true
"null": "null"
yes: yes
"#
    );
    let Anchor::Unknown { raw: read, .. } = from_str::<Anchor>(&text).unwrap() else {
        panic!("expected Anchor::Unknown");
    };
    assert_eq!(read, raw);
}
