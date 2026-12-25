//! What the emitted skills tell the model to use: commands of the rdm that
//! emitted them, tools that pi has, and files that are installed.
//!
//! The skills are the input here. What is observed is the parser of `rdm`,
//! the real pi and the emitted directory. How a skill says something is not
//! looked at.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Stdio;

use regex::{Captures, Regex};

use crate::node_process::Root;
use crate::real_pi::declared_tools;
use crate::scripted::emit;
use crate::skill_commands::{bash_lines, words};

/// The skills that take a phase, a task or a whole roadmap to `reviewed`.
const LANE_SKILLS: [&str; 3] = ["rdm-autopilot", "rdm-do", "rdm-dispatch-phase"];

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

/// The names of the files and directories in `dir`, without `.js`.
fn names(dir: &Path) -> BTreeSet<String> {
    fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .map(|name| name.trim_end_matches(".js").to_owned())
        .collect()
}

/// Each skill that pi gets, with its text.
fn pi_skills(root: &Root) -> Vec<(String, String)> {
    emit(root, "pi", "project");
    let dir = root.join("project/.pi/skills");
    let read = |name: String| {
        let text = fs::read_to_string(dir.join(&name).join("SKILL.md")).unwrap();
        (name, text)
    };
    names(&dir).into_iter().map(read).collect()
}

/// A command that a skill gives, with its placeholders. A `mention` may leave
/// out arguments.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Command {
    text: String,
    mention: bool,
}

/// The commands of a skill's `bash` blocks. A comment beside or between them
/// can give the form of a command for a task: a whole one, one without `rdm`,
/// or an option that takes the place of the last one before the project.
fn block_commands(skill: &str) -> Vec<String> {
    let code = regex(r"^\s*(?:cd \S+ && )?((?:rdm|<rdmBin>) .*)$");
    let comment = regex(r"^(|.*?\s)#\s+(.*)$");
    let other_form = regex(r"(?:\bor|\btask form|\btask mode): (.+)$");
    let last_option = regex(r" --\S+ \S+<proj-flag>");
    let mut commands = Vec::new();
    for line in bash_lines(skill).join("\n").replace("\\\n", " ").lines() {
        let (before, comment) = match comment.captures(line) {
            Some(parts) => (parts[1].to_owned(), parts[2].to_owned()),
            None => (line.to_owned(), String::new()),
        };
        let command = code.captures(before.trim_end()).map(|c| c[1].to_owned());
        if let Some(form) = other_form.captures(&comment) {
            let form = &form[1];
            if code.is_match(form) {
                commands.push(form.to_owned());
            } else if form.starts_with("--") {
                let command = command.as_deref().unwrap();
                let option = format!(" {form}<proj-flag>");
                commands.push(last_option.replace(command, option).into_owned());
            } else if comment.starts_with("or: ") {
                commands.push(format!("rdm {form}"));
            }
        }
        commands.extend(command);
    }
    commands
}

/// The commands in a skill's text: the code spans that start with `rdm`, or
/// with one of its commands that has subcommands. One with an ellipsis stands
/// for several.
fn mentioned_commands(skill: &str) -> Vec<String> {
    let text = regex(r"(?ms)^\s*```.*?^\s*```\s*$").replace_all(skill, "\n\n");
    let span = regex("`([^`]+)`");
    let command = regex(
        r"^(?:(?:rdm|<rdmBin>) |(?:guidance|link|model|phase|plan|review|roadmap|run|task|verify|worktree) [a-z])",
    );
    let mut commands = Vec::new();
    // An unpaired backtick reaches no further than its paragraph.
    for paragraph in text.split("\n\n") {
        for span in span.captures_iter(paragraph) {
            let span = span[1].split_whitespace().collect::<Vec<_>>().join(" ");
            if !command.is_match(&span) || span.contains('…') || span.contains("...") {
                continue;
            }
            let named = span.starts_with("rdm ") || span.starts_with("<rdmBin> ");
            commands.push(if named { span } else { format!("rdm {span}") });
        }
    }
    commands
}

/// Every command of a skill, with one entry for each choice in brackets.
fn commands(skill: &str) -> BTreeSet<Command> {
    let choice = regex(r"\[([^\[\]|]+)\|([^\[\]|]+)\]");
    let blocks = block_commands(skill).into_iter().map(|c| (c, false));
    let mentions = mentioned_commands(skill).into_iter().map(|c| (c, true));
    let of = |(text, mention): (String, bool)| {
        let sides: Vec<String> = match choice.captures(&text) {
            Some(sides) => [1, 2]
                .map(|side| choice.replace(&text, sides[side].trim()).into_owned())
                .into(),
            None => vec![text.clone()],
        };
        sides.into_iter().map(move |text| Command { text, mention })
    };
    blocks.chain(mentions).flat_map(of).collect()
}

/// The arguments of a command, with a value for each placeholder.
fn arguments(command: &str) -> Vec<String> {
    let command = command
        .replace("<rdmBin>", "rdm")
        .replace("<proj-flag>", " --project demo")
        .replace("<preset-flag>", " --preset fable");
    // Without a here-document.
    let command = command.split(" <<").next().unwrap();
    let value = |placeholder: &Captures| match &placeholder[1] {
        "status" => "reviewed",
        "reviewer" => "correctness",
        "T" | "hint" => "medium",
        _ => "1",
    };
    let command = regex("<([^<>]+)>").replace_all(command, value);
    words(&command).split_off(1)
}

/// What the parser of `rdm` says against a command, if anything.
fn refusal(root: &Root, command: &Command) -> Option<String> {
    let output = root
        .sandbox
        .rdm()
        .arg("--root")
        .arg(root.mkdir("empty/plan"))
        .args(arguments(&command.text))
        .current_dir(root.mkdir("empty/cwd"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8(output.stderr).unwrap();
    // `rdm verify run` ends with 2 as well.
    let refused = output.status.code() == Some(2)
        && (said.contains("Usage: ") || said.contains("try '--help'"));
    // Without a subcommand, the parser prints the help and no error.
    let incomplete = !said.contains("error: ")
        || said.contains("required arguments were not provided")
        || said.contains("a value is required for")
        || said.contains("requires a subcommand");
    (refused && !(command.mention && incomplete)).then_some(said)
}

#[test]
fn every_command_in_the_pi_skills_parses() {
    let root = Root::new();
    let mut refused = String::new();
    for (name, text) in pi_skills(&root) {
        let commands = commands(&text);
        if LANE_SKILLS.contains(&name.as_str()) {
            assert!(!commands.is_empty(), "no command found in {name}");
        }
        for command in &commands {
            if let Some(said) = refusal(&root, command) {
                refused += &format!("{name}: {}\n{said}\n", command.text);
            }
        }
    }
    assert!(refused.is_empty(), "{refused}");
}

#[test]
fn every_tool_the_pi_skills_name_exists() {
    let tool = regex(r"\b([A-Za-z]\w*)\(\{|\bthe\s+`(\w+)`\s+tool\b");
    let root = Root::new();
    let declared = declared_tools();
    for (name, text) in pi_skills(&root) {
        let mut found = 0;
        for call in tool.captures_iter(&text) {
            let tool = call.get(1).or(call.get(2)).unwrap().as_str();
            assert!(declared.iter().any(|t| t == tool), "{name} names {tool}");
            found += 1;
        }
        if LANE_SKILLS.contains(&name.as_str()) {
            assert!(found > 0, "no tool found in {name}");
        }
    }
}

/// Whether a file under `dir` has a path that ends with `path`.
fn holds(dir: &Path, path: &Path) -> bool {
    fs::read_dir(dir).unwrap().any(|entry| {
        let entry = entry.unwrap().path();
        entry.ends_with(path) || (entry.is_dir() && holds(&entry, path))
    })
}

#[test]
fn the_lane_skills_come_with_every_file_they_name() {
    let root = Root::new();
    emit(&root, "claude", "claude");
    let shipped = |dir: &str| names(&root.join("claude/.claude").join(dir));
    let shipped = &shipped("skills") | &shipped("workflows");

    let skills = pi_skills(&root);
    let scripts = root.join("project/.pi/extensions/rdm/workflows");
    let mut installed = names(&scripts);
    installed.extend(skills.iter().map(|(name, _)| name.clone()));
    for skill in LANE_SKILLS {
        let (_, text) = skills.iter().find(|(name, _)| name == skill).unwrap();
        for word in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-') {
            let missing = shipped.contains(word) && !installed.contains(word);
            assert!(!missing, "{skill} names {word}, which pi does not get");
        }
    }

    // Any other file. `rdm-dispatch-phase` also names files of the user's
    // project, which nothing here can tell apart.
    let (_, autopilot) = skills
        .iter()
        .find(|(name, _)| name == "rdm-autopilot")
        .unwrap();
    let without_urls = regex(r"https?://\S+").replace_all(autopilot, "");
    for path in regex(r"[\w./-]+\.(?:md|js|mjs|json)\b").find_iter(&without_urls) {
        let path = path.as_str().trim_start_matches("./");
        assert!(
            holds(&root.join("project/.pi"), Path::new(path)),
            "rdm-autopilot names {path}, which pi does not get"
        );
    }
}
