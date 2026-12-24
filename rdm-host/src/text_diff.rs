//! The unified diff of two texts, line by line.

use std::fmt::{self, Write};

use gix_imara_diff::{
    Algorithm, Diff, InternedInput, Interner, Token, UnifiedDiffConfig, UnifiedDiffPrinter,
};

/// What git writes under a last line that ends without a newline.
const NO_NEWLINE: &str = "\\ No newline at end of file";

/// The hunks that turn `before` into `after`, with three lines of context and
/// no file header; empty when the two are equal.
pub(crate) fn unified(before: &str, after: &str) -> String {
    let input = InternedInput::new(before, after);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    let printer = Printer(&input.interner);
    diff.unified_diff(&printer, UnifiedDiffConfig::default(), &input)
        .to_string()
}

/// Writes hunks as git does: an empty side starts at line 0, and a line
/// without a newline is followed by [`NO_NEWLINE`].
struct Printer<'a>(&'a Interner<&'a str>);

impl Printer<'_> {
    fn line(&self, mut f: impl Write, sign: char, token: Token) -> fmt::Result {
        let line = self.0[token];
        write!(f, "{sign}{line}")?;
        if !line.ends_with('\n') {
            write!(f, "\n{NO_NEWLINE}\n")?;
        }
        Ok(())
    }
}

impl UnifiedDiffPrinter for Printer<'_> {
    fn display_header(
        &self,
        mut f: impl Write,
        start_before: u32,
        start_after: u32,
        len_before: u32,
        len_after: u32,
    ) -> fmt::Result {
        let first = |start: u32, len: u32| if len == 0 { start } else { start + 1 };
        writeln!(
            f,
            "@@ -{},{len_before} +{},{len_after} @@",
            first(start_before, len_before),
            first(start_after, len_after),
        )
    }

    fn display_context_token(&self, f: impl Write, token: Token) -> fmt::Result {
        self.line(f, ' ', token)
    }

    fn display_hunk(&self, mut f: impl Write, before: &[Token], after: &[Token]) -> fmt::Result {
        for (sign, tokens) in [('-', before), ('+', after)] {
            for &token in tokens {
                self.line(&mut f, sign, token)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers from `first` to `last`, a line each, those of `changed`
    /// marked.
    fn numbers(first: u32, last: u32, changed: &[u32]) -> String {
        (first..=last)
            .map(|n| match changed.contains(&n) {
                true => format!("{n} changed\n"),
                false => format!("{n}\n"),
            })
            .collect()
    }

    #[test]
    fn equal_texts_have_no_diff() {
        for text in ["", "one\ntwo\n", "no newline"] {
            assert_eq!(unified(text, text), "");
        }
    }

    #[test]
    fn a_text_against_nothing_is_added_or_removed_whole() {
        assert_eq!(unified("", "one\ntwo\n"), "@@ -0,0 +1,2 @@\n+one\n+two\n");
        assert_eq!(unified("one\ntwo\n", ""), "@@ -1,2 +0,0 @@\n-one\n-two\n");
    }

    #[test]
    fn a_change_has_three_lines_of_context() {
        assert_eq!(
            unified(&numbers(1, 9, &[]), &numbers(1, 9, &[5])),
            "@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-5\n+5 changed\n 6\n 7\n 8\n"
        );
    }

    #[test]
    fn changes_apart_are_separate_hunks_and_near_ones_are_joined() {
        let before = numbers(1, 12, &[]);
        // Six lines between them are the context of both.
        assert_eq!(
            unified(&before, &numbers(1, 12, &[2, 9])),
            "@@ -1,12 +1,12 @@\n 1\n-2\n+2 changed\n 3\n 4\n 5\n 6\n 7\n 8\n-9\n+9 changed\n \
             10\n 11\n 12\n"
        );
        assert_eq!(
            unified(&before, &numbers(1, 12, &[2, 10])),
            "@@ -1,5 +1,5 @@\n 1\n-2\n+2 changed\n 3\n 4\n 5\n\
             @@ -7,6 +7,6 @@\n 7\n 8\n 9\n-10\n+10 changed\n 11\n 12\n"
        );
    }

    #[test]
    fn a_missing_last_newline_is_marked_on_the_side_that_lacks_it() {
        let mark = "\\ No newline at end of file\n";
        assert_eq!(
            unified("a\nb\n", "a\nb"),
            format!("@@ -1,2 +1,2 @@\n a\n-b\n+b\n{mark}")
        );
        assert_eq!(
            unified("a\nb", "a\nb\n"),
            format!("@@ -1,2 +1,2 @@\n a\n-b\n{mark}+b\n")
        );
        assert_eq!(
            unified("a\nb", "c\nb"),
            format!("@@ -1,2 +1,2 @@\n-a\n+c\n b\n{mark}")
        );
        assert_eq!(unified("", "a"), format!("@@ -0,0 +1,1 @@\n+a\n{mark}"));
    }
}
