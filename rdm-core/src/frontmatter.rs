//! The kernel's YAML frontmatter reader and writer, as rdm-core reaches
//! it, and its tests over rdm's own document types.

pub(crate) use rdm_kernel::frontmatter::*;

/// Reads `text`, the YAML between a document's `---` delimiters, into `T`:
/// [`from_frontmatter`] under the name tests use.
#[cfg(test)]
pub(crate) use rdm_kernel::frontmatter::from_frontmatter as from_str;

#[cfg(test)]
mod tests {
    use crate::item_ref::ItemRef;
    use serde_json::json;

    use super::*;
    use crate::model::{Anchor, Phase, PhaseStatus, ReviewTarget, Run, RunTarget, Task};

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

    fn task_titled(title_yaml: &str) -> String {
        format!(
            "project: p\ntitle: {title_yaml}\nstatus: open\npriority: high\ncreated: 2026-03-14\n"
        )
    }

    fn run_yaml(id: &str, target: &str, args: &str) -> String {
        format!(
            "id: {id}\nproject: rdm\ndriver: autopilot\nroadmap: {target}\nargs: {args}\n\
             status: open\nstarted: 2026-09-24T15:30:12.345Z\nstop_reason: {args}\nunits: []\n"
        )
    }

    // -- scalars keep the type the old reader gave them --

    #[test]
    fn a_bare_word_stays_a_string_in_a_typed_field() {
        for word in BARE_WORDS {
            let yaml = format!("{}tags:\n- {word}\n- z\n", task_titled(word));
            let task: Task = from_str(&yaml).unwrap();
            assert_eq!(task.title, word);
            assert_eq!(task.tags, Some(vec![word.to_string(), "z".to_string()]));
        }
    }

    #[test]
    fn a_bare_word_stays_a_string_in_a_review_target() {
        for word in BARE_WORDS {
            let yaml = format!("kind: phase\nroadmap: {word}\nstem: {word}\n");
            assert_eq!(
                from_str::<ReviewTarget>(&yaml).unwrap(),
                ReviewTarget::Item(ItemRef::Phase {
                    roadmap: word.to_string(),
                    stem: word.to_string(),
                })
            );
        }
    }

    #[test]
    fn a_bare_word_stays_a_string_in_a_run() {
        for word in BARE_WORDS {
            let run: Run = from_str(&run_yaml(word, word, word)).unwrap();
            assert_eq!(run.id, word);
            assert_eq!(run.target, RunTarget::Roadmap(word.to_string()));
            assert_eq!(run.args.as_deref(), Some(word));
            assert_eq!(run.stop_reason.as_deref(), Some(word));
        }
    }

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
    fn a_bare_word_stays_a_string_in_an_unrecognised_anchor() {
        // Nothing here expects a string, so a misread word does not fail to
        // load: it would quietly come back as a number.
        for word in BARE_WORDS {
            let yaml = format!("anchor_type: heading-path\nmark: {word}\nmarks:\n- {word}\n");
            let anchor: Anchor = from_str(&yaml).unwrap();
            let Anchor::Unknown { raw, .. } = anchor else {
                panic!("expected Anchor::Unknown, got {anchor:?}");
            };
            assert_eq!(raw.get("mark"), Some(&json!(word)));
            assert_eq!(raw.get("marks"), Some(&json!([word])));
        }
    }

    #[test]
    fn a_bare_word_reads_back_as_the_writer_wrote_it() {
        for word in BARE_WORDS {
            let target = ReviewTarget::Item(ItemRef::Phase {
                roadmap: word.to_string(),
                stem: word.to_string(),
            });
            let anchor = Anchor::TextQuote {
                quote: word.to_string(),
                prefix: word.to_string(),
                suffix: word.to_string(),
            };
            let written = to_string(&target).unwrap();
            assert_eq!(from_str::<ReviewTarget>(&written).unwrap(), target);
            let written = to_string(&anchor).unwrap();
            assert_eq!(from_str::<Anchor>(&written).unwrap(), anchor);
        }
    }

    #[test]
    fn a_number_the_old_reader_read_stays_a_number_where_the_type_is_guessed() {
        let cases = [
            ("0x1F", json!(31)),
            ("+0x1F", json!(31)),
            ("-0x1F", json!(-31)),
            ("0o17", json!(15)),
            ("0b101", json!(5)),
            ("+12", json!(12)),
            ("-12", json!(-12)),
            ("-0", json!(0)),
            ("1e3", json!(1000.0)),
            ("1E3", json!(1000.0)),
            ("+.5", json!(0.5)),
            ("1.", json!(1.0)),
            ("-1.5e-3", json!(-0.0015)),
        ];
        for (text, expected) in cases {
            let anchor: Anchor =
                from_str(&format!("anchor_type: heading-path\nn: {text}\n")).unwrap();
            let Anchor::Unknown { raw, .. } = anchor else {
                panic!("expected Anchor::Unknown, got {anchor:?}");
            };
            assert_eq!(raw.get("n"), Some(&expected), "{text}");
        }
    }

    #[test]
    fn a_problem_after_a_bare_word_keeps_its_position() {
        let err = from_str::<Phase>("phase: 1\ntitle: 0X1F\nstatus: nearly\n").unwrap_err();
        assert_eq!((err.line(), err.column()), (Some(3), Some(9)));
    }

    #[test]
    fn a_commit_id_of_digits_and_one_e_reads_back_as_itself() {
        // Forty characters that spell a float far too large to hold. Both
        // ends of the range do, so two scalars have to be quoted.
        let head = "12345e6789012345678901234567890123456789";
        let base = "9e87654321098765432109876543210987654321";
        let yaml = format!("kind: change\nhead: {head}\nbase: {base}\n");
        assert_eq!(
            from_str::<ReviewTarget>(&yaml).unwrap(),
            ReviewTarget::Change {
                head: head.to_string(),
                base: Some(base.to_string()),
            }
        );
    }

    #[test]
    fn an_overflowing_exponent_reads_back_as_itself_in_a_run() {
        let run: Run = from_str(&run_yaml("1e999", "auth", "1e999")).unwrap();
        assert_eq!(run.id, "1e999");
        assert_eq!(run.args.as_deref(), Some("1e999"));
        assert_eq!(run.stop_reason.as_deref(), Some("1e999"));
    }

    #[test]
    fn an_unrecognised_anchor_keeps_an_overflowing_scalar_as_its_text() {
        let anchor: Anchor =
            from_str("anchor_type: heading-path\nweight: 1e999\nlimit: .inf\n").unwrap();
        let Anchor::Unknown { raw, .. } = anchor else {
            panic!("expected Anchor::Unknown, got {anchor:?}");
        };
        assert_eq!(raw.get("weight"), Some(&json!("1e999")));
        assert_eq!(raw.get("limit"), Some(&json!(".inf")));
    }

    #[test]
    fn a_number_stays_a_number_where_the_type_is_guessed() {
        let anchor: Anchor =
            from_str("anchor_type: heading-path\ndepth: 3\nweight: 1.5\nhex: 0x1F\n").unwrap();
        let Anchor::Unknown { raw, .. } = anchor else {
            panic!("expected Anchor::Unknown, got {anchor:?}");
        };
        assert_eq!(raw.get("depth"), Some(&json!(3)));
        assert_eq!(raw.get("weight"), Some(&json!(1.5)));
        assert_eq!(raw.get("hex"), Some(&json!(31)));
    }

    // -- numbers that are not finite --

    /// The spellings the old reader read as a number that is not finite.
    const NON_FINITE: [&str; 9] = [
        ".inf", ".Inf", ".INF", "+.inf", "-.inf", "-.INF", ".nan", ".NaN", ".NAN",
    ];

    #[test]
    fn thousands_of_non_finite_numbers_under_an_unknown_key_leave_the_known_fields_readable() {
        let junk: String = NON_FINITE
            .iter()
            .cycle()
            .take(6000)
            .map(|number| format!("- {number}\n"))
            .collect();
        let yaml = format!("{}junk:\n{junk}tags:\n- z\n", task_titled("T"));
        let task: Task = from_str(&yaml).unwrap();
        assert_eq!(task.project, "p");
        assert_eq!(task.title, "T");
        assert_eq!(task.status, crate::model::TaskStatus::Open);
        assert_eq!(task.priority, crate::model::Priority::High);
        assert_eq!(task.tags, Some(vec!["z".to_string()]));
    }

    #[test]
    fn thousands_of_non_finite_numbers_are_each_kept_as_their_text_where_the_type_is_guessed() {
        let marks: Vec<&str> = NON_FINITE.iter().copied().cycle().take(6000).collect();
        let yaml = format!(
            "anchor_type: heading-path\nmarks: [{}]\nafter: 3\n",
            marks.join(", ")
        );
        let anchor: Anchor = from_str(&yaml).unwrap();
        let Anchor::Unknown { raw, .. } = anchor else {
            panic!("expected Anchor::Unknown, got {anchor:?}");
        };
        assert_eq!(raw.get("marks"), Some(&json!(marks)));
        assert_eq!(raw.get("after"), Some(&json!(3)));
    }

    #[test]
    fn a_non_finite_number_does_not_hide_a_syntax_error_after_it() {
        // The reader reads as it goes and, where the type is guessed, it
        // refuses such a number: left bare, the number would be the problem
        // reported, though it is the open quote that keeps the file from
        // loading.
        let broken = "phase: 1\ntitle: \"T\nstatus: done\n";
        let err = from_str::<Phase>(&format!("junk: [.inf, .nan, 1e999]\n{broken}")).unwrap_err();
        let twin = from_str::<Phase>(&format!("junk: [abcd, abcd, abcde]\n{broken}")).unwrap_err();
        assert_eq!(err, twin);
        assert_eq!((err.line(), err.column()), (Some(3), Some(8)));
    }

    // -- mappings keep the old reader's rules --

    const PHASE: &str = "phase: 1\ntitle: T\nstatus: done\n";

    #[test]
    fn a_merge_key_is_not_expanded() {
        let phase: Phase = from_str(&format!("{PHASE}<<: {{commit: abc}}\n")).unwrap();
        assert_eq!(phase.commit, None);
    }

    #[test]
    fn a_repeated_unknown_key_is_ignored() {
        let phase: Phase = from_str(&format!("{PHASE}bogus: 1\nbogus: 2\n")).unwrap();
        assert_eq!(phase.title, "T");
        assert_eq!(phase.status, PhaseStatus::Done);
    }

    #[test]
    fn a_repeated_known_field_is_an_error() {
        let err = from_str::<Phase>(&format!("{PHASE}title: U\n")).unwrap_err();
        assert!(err.problem().contains("duplicate field `title`"), "{err:?}");
    }

    #[test]
    fn a_quoted_scalar_continued_below_its_key_reads_as_the_old_reader_did() {
        let phase: Phase = from_str("phase: 1\ntitle: \"a\nb\"\nstatus: done\n").unwrap();
        assert_eq!(phase.title, "a b");
    }

    #[test]
    fn a_binary_tagged_string_is_its_text() {
        let task: Task = from_str(&task_titled("!!binary aGk=")).unwrap();
        assert_eq!(task.title, "aGk=");
    }

    // -- U+2028 and U+2029 --

    #[test]
    fn a_line_separator_in_a_quoted_scalar_reads_as_a_break_and_keeps_the_next_key() {
        for separator in ['\u{2028}', '\u{2029}'] {
            // What the old writer produced for the title `a<separator>b`.
            let task: Task = from_str(&task_titled(&format!("'a{separator}  b'"))).unwrap();
            assert_eq!(task.title, "a b");
            assert_eq!(task.project, "p");
            assert_eq!(task.status, crate::model::TaskStatus::Open);
        }
    }

    #[test]
    fn a_line_separator_in_a_block_scalar_reads_as_a_break_and_keeps_the_next_key() {
        // What the old writer produced for `one\ntwo<LS>three\n`.
        let task: Task = from_str(&task_titled("|\n  one\n  two\u{2028}  three")).unwrap();
        assert_eq!(task.title, "one\ntwo\nthree\n");
        assert_eq!(task.status, crate::model::TaskStatus::Open);
    }

    #[test]
    fn a_line_separator_ending_a_block_scalar_keeps_the_next_key() {
        // What the old writer produced for `one\ntwo<LS>`: the separator is
        // the only thing between the scalar and the key after it.
        let yaml = "project: p\ntitle: |\n  one\n  two\u{2028}status: open\npriority: high\n\
                    created: 2026-03-14\n";
        let task: Task = from_str(yaml).unwrap();
        assert_eq!(task.title, "one\ntwo\n");
        assert_eq!(task.status, crate::model::TaskStatus::Open);
        assert_eq!(task.priority, crate::model::Priority::High);
    }

    // -- errors --

    #[test]
    fn a_bare_null_for_a_required_string_is_an_error_with_its_position() {
        for null in ["", " ~", " null"] {
            let err =
                from_str::<Phase>(&format!("phase: 1\ntitle:{null}\nstatus: done\n")).unwrap_err();
            assert_eq!(err.line(), Some(2), "{err:?}");
            assert!(err.column().is_some(), "{err:?}");
            assert!(!err.problem().is_empty(), "{err:?}");
            assert_eq!(err.document(), None);
        }
    }

    #[test]
    fn an_optional_field_left_empty_is_absent() {
        let phase: Phase = from_str(&format!("{PHASE}commit:\ntags: ~\n")).unwrap();
        assert_eq!(phase.commit, None);
        assert_eq!(phase.tags, None);
    }

    #[test]
    fn a_problem_is_one_line_of_text_without_its_position() {
        let cases = [
            // A type error, a syntax error and a structural one.
            ("phase: 1\ntitle: T\nstatus: nearly\n", 3),
            ("phase: 1\ntitle: \"T\nstatus: done\n", 2),
            ("phase: 1\ntitle: T\nstatus: done\ntags: nope\n", 4),
        ];
        for (text, line) in cases {
            let err = from_str::<Phase>(text).unwrap_err();
            assert_eq!(err.line(), Some(line), "{err:?}");
            assert!(!err.problem().is_empty(), "{err:?}");
            assert!(!err.problem().contains('\n'), "{err:?}");
            assert!(!err.problem().contains(" at line "), "{err:?}");
            assert_eq!(
                err.to_string(),
                format!(
                    "{} at line {line}, column {}",
                    err.problem(),
                    err.column().unwrap()
                )
            );
        }
    }

    #[test]
    fn a_mistyped_value_says_what_was_found() {
        let err = from_str::<Phase>("phase: 1\ntitle: T\nstatus: nearly\n").unwrap_err();
        assert!(
            err.problem().contains("unknown variant `nearly`"),
            "{err:?}"
        );
        assert_eq!((err.line(), err.column()), (Some(3), Some(9)));
    }

    // -- a problem is placed in the text as it was given --

    /// The line and column of the problem reading `text` as a phase.
    fn position(text: &str) -> (u64, u64) {
        let err = from_str::<Phase>(text).unwrap_err();
        (err.line().unwrap(), err.column().unwrap())
    }

    /// Asserts that the problem in `text` is reported at `expected`, and
    /// that so is the one in `twin`: the same text, character for character,
    /// but for holding nothing the adapter rewrites, so the position is the
    /// reader's own.
    fn assert_placed_like_its_twin(text: &str, twin: &str, expected: (u64, u64)) {
        assert_eq!(position(twin), expected, "the twin {twin:?}");
        assert_eq!(position(text), expected, "{text:?}");
    }

    #[test]
    fn a_problem_after_a_line_separator_keeps_its_line() {
        for separator in ['\u{2028}', '\u{2029}'] {
            for eol in ["\n", "\r\n", "\r"] {
                assert_placed_like_its_twin(
                    &format!("phase: 1{eol}title: 'a{separator}  b'{eol}status: nearly{eol}"),
                    &format!("phase: 1{eol}title: 'a   b'{eol}status: nearly{eol}"),
                    (3, 9),
                );
            }
            // Three of them, in two scalars.
            assert_placed_like_its_twin(
                &format!(
                    "phase: 1\ntitle: 'a{separator}  b{separator}  c'\n\
                     commit: \"d{separator}  e\"\nstatus: nearly\n"
                ),
                "phase: 1\ntitle: 'a   b   c'\ncommit: \"d   e\"\nstatus: nearly\n",
                (4, 9),
            );
        }
    }

    #[test]
    fn a_problem_on_the_line_of_a_bare_word_keeps_its_column() {
        let cases = [
            // After one quoted word, after two, and after two numbers that
            // are not finite.
            (
                "{phase: 1, title: 0X1F, status: nearly}\n",
                "{phase: 1, title: abcd, status: nearly}\n",
                (1, 33),
            ),
            (
                "{title: 0X1F, commit: -0B1, phase: 1, status: nearly}\n",
                "{title: abcd, commit: abcd, phase: 1, status: nearly}\n",
                (1, 47),
            ),
            (
                "{junk: .inf, more: .NaN, phase: 1, title: T, status: nearly}\n",
                "{junk: abcd, more: abcd, phase: 1, title: T, status: nearly}\n",
                (1, 54),
            ),
            // A byte order mark that opens the line is not a column.
            (
                "\u{feff}{phase: 1, title: 0X1F, status: nearly}\n",
                "\u{feff}{phase: 1, title: abcd, status: nearly}\n",
                (1, 33),
            ),
        ];
        for (text, twin, expected) in cases {
            assert_placed_like_its_twin(text, twin, expected);
        }
    }

    #[test]
    fn a_problem_on_a_line_that_is_not_ascii_keeps_its_column() {
        // A column is a character, whatever its width in bytes.
        assert_placed_like_its_twin(
            "{title: é中文, commit: 0X1F, phase: 1, status: nearly}\n",
            "{title: é中文, commit: abcd, phase: 1, status: nearly}\n",
            (1, 46),
        );
        // A separator, a bare word and a number that is not finite, all
        // ahead of the problem on its line.
        assert_placed_like_its_twin(
            "{title: 'é\u{2028} 中', commit: 0X1F, junk: .inf, phase: 1, status: nearly}\n",
            "{title: 'é  中', commit: abcd, junk: abcd, phase: 1, status: nearly}\n",
            (1, 61),
        );
    }

    #[test]
    fn a_problem_after_every_kind_of_rewrite_keeps_its_position() {
        // Two numbers that are not finite, a bare word, two separators and
        // a block scalar that runs into the end of the text.
        assert_placed_like_its_twin(
            "junk: [.inf, .nan]\ncommit: 0X1F\ntitle: 'a\u{2028}  b\u{2029}  c'\nphase: 1\n\
             status: |\n  nearly",
            "junk: [abcd, abcd]\ncommit: abcd\ntitle: 'a   b   c'\nphase: 1\n\
             status: |\n  nearly\n",
            (6, 3),
        );
    }

    #[test]
    fn a_problem_in_a_block_scalar_at_the_end_of_the_text_keeps_its_position() {
        // The header gains a character, loses none, or swaps one.
        for header in ["|", ">", "|+", "|2", "|+2"] {
            let text = format!("phase: 1\ntitle: T\nstatus: {header}\n  nearly");
            assert_placed_like_its_twin(&text, &format!("{text}\n"), (4, 3));
        }
    }

    #[test]
    fn a_problem_at_a_rewritten_word_or_separator_is_placed_there() {
        // The quoted word is itself the problem.
        assert_eq!(position("phase: 1\ntitle: T\nstatus: 0X1F\n"), (3, 9));
        assert_eq!(
            position("{title: 0X1F, phase: 1, status: +.nan}\n"),
            (1, 33)
        );
        // A separator is a character of its line, so what follows it is
        // further along that line, not on the next one.
        assert_eq!(
            position("phase: 1\ntitle: T\u{2028}status: nearly\n"),
            (2, 18)
        );
        assert_eq!(
            position("phase: 1\ntitle: \"T\u{2028}\" x\nstatus: done\n"),
            (2, 13)
        );
    }

    #[test]
    fn a_syntax_error_after_a_rewrite_keeps_its_position() {
        let cases = [
            (
                "title: 'a\u{2028}  b'\nphase: 1\nstatus: \"done\n",
                "title: 'a   b'\nphase: 1\nstatus: \"done\n",
                (3, 9),
            ),
            (
                "junk: .inf\ncommit: 0X1F\nphase: 1\ntitle: T\nstatus: [done\n",
                "junk: abcd\ncommit: abcd\nphase: 1\ntitle: T\nstatus: [done\n",
                (5, 9),
            ),
            (
                "{junk: .inf, commit: 0X1F, phase: 1, title: \"T}\n",
                "{junk: abcd, commit: abcd, phase: 1, title: \"T}\n",
                (1, 45),
            ),
        ];
        for (text, twin, expected) in cases {
            assert_placed_like_its_twin(text, twin, expected);
        }
    }

    // -- what the writer writes --
    //
    // These pin rdm's on-disk format. A change to the text expected here
    // reformats every plan file the next time rdm writes it.

    /// The text written for `value` where another value follows it.
    fn written(value: &str) -> String {
        to_string(&json!({"k": value, "z": 1})).unwrap()
    }

    #[test]
    fn a_date_a_timestamp_and_a_yes_are_written_bare() {
        for value in [
            "yes",
            "no",
            "on",
            "off",
            "2026-03-14",
            "2026-03-14T10:00:00Z",
        ] {
            assert_eq!(written(value), format!("k: {value}\nz: 1\n"));
        }

        // And as the models hold them.
        let task: Task = from_str(&format!("{}tags:\n- yes\n", task_titled("T"))).unwrap();
        assert_eq!(
            to_string(&task).unwrap(),
            "project: p\ntitle: T\nstatus: open\npriority: high\ncreated: 2026-03-14\n\
             tags:\n- yes\n"
        );
        let run: Run = from_str(&run_yaml("r", "auth", "on")).unwrap();
        assert_eq!(
            to_string(&run).unwrap(),
            "id: r\nproject: rdm\ndriver: autopilot\nroadmap: auth\nargs: on\nstatus: open\n\
             started: 2026-09-24T15:30:12.345Z\nstop_reason: on\nunits: []\n"
        );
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
}
