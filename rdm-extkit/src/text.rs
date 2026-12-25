//! Text of a source repository, made safe to show to a reader
//! ([`visible`]).

use std::borrow::Cow;
use std::fmt::Write as _;

/// `text` with every control character but tab written out, and those that
/// change the direction of the text around them. Source text is not trusted:
/// it could steer a terminal, or show a line as another one.
///
/// A line feed is written out too, so the result is always one line. It is
/// for text that is shown; the JSON of an operation keeps the text as it is.
///
/// # Examples
///
/// ```
/// use rdm_extkit::text::visible;
///
/// assert_eq!(visible("src/store.rs"), "src/store.rs");
/// assert_eq!(visible("a\nb\u{1b}[2J"), "a\\nb\\u{1b}[2J");
/// ```
// docs/standards/threat-model.md#trust-3--source-text-from-a-projects-outside-contributors-is-not-trusted
// This alone decides what of such text is safe to show: an extension passes
// every string from a source repository through it on its way to a reader.
#[must_use]
pub fn visible(text: &str) -> Cow<'_, str> {
    let hidden = |c: char| {
        (c.is_control() && c != '\t')
            || matches!(
                c,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
    };
    if !text.contains(hidden) {
        return Cow::Borrowed(text);
    }
    let mut shown = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        if hidden(c) {
            let _ = write!(shown, "{}", c.escape_default());
        } else {
            shown.push(c);
        }
    }
    Cow::Owned(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_would_steer_a_terminal_or_turn_a_line_is_written_out() {
        assert_eq!(visible("a\tb é"), "a\tb é");
        assert_eq!(visible("\u{1b}[2J\r"), "\\u{1b}[2J\\r");
        assert_eq!(visible("x\u{202e}y\u{9b}"), "x\\u{202e}y\\u{9b}");
        for (control, shown) in [
            ('\u{061c}', "\\u{61c}"),
            ('\u{200e}', "\\u{200e}"),
            ('\u{200f}', "\\u{200f}"),
            ('\u{202a}', "\\u{202a}"),
            ('\u{202b}', "\\u{202b}"),
            ('\u{202c}', "\\u{202c}"),
            ('\u{202d}', "\\u{202d}"),
            ('\u{202e}', "\\u{202e}"),
            ('\u{2066}', "\\u{2066}"),
            ('\u{2067}', "\\u{2067}"),
            ('\u{2068}', "\\u{2068}"),
            ('\u{2069}', "\\u{2069}"),
        ] {
            assert_eq!(visible(&control.to_string()), shown);
        }
    }
}
