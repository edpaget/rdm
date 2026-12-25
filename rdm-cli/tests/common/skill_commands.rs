//! Reads the shell commands of an emitted skill.
//!
//! Included with `#[path = "../common/skill_commands.rs"] mod skill_commands;`
//! by the `distribution` and `pi_workflow_host` binaries.

/// The fenced ```bash blocks of a Markdown document, one entry per line.
pub fn bash_lines(markdown: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in markdown.lines() {
        if inside {
            if line.trim_start().starts_with("```") {
                inside = false;
            } else {
                out.push(line.to_owned());
            }
        } else if line.trim_start() == "```bash" {
            inside = true;
        }
    }
    out
}

/// Splits one shell command line into words (single and double quotes,
/// backslash escapes; `#` starts a comment between words). Expansions are
/// kept as text: the words only select which line to run.
pub fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            '#' if !in_word => break,
            '\'' => {
                in_word = true;
                for q in chars.by_ref() {
                    if q == '\'' {
                        break;
                    }
                    cur.push(q);
                }
            }
            '"' => {
                in_word = true;
                while let Some(q) = chars.next() {
                    match q {
                        '"' => break,
                        '\\' => cur.extend(chars.next()),
                        _ => cur.push(q),
                    }
                }
            }
            '\\' => {
                in_word = true;
                cur.extend(chars.next());
            }
            _ => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        words.push(cur);
    }
    words
}
