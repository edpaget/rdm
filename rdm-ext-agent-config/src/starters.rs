//! The starter guidance documents `rdm agent-config --guidance` writes, for
//! a project to edit into its own, and the directory they go in.

/// A starter guidance document, with its file name and content.
pub struct GuidanceStarter {
    /// The file's name, in the directory the project keeps its guidance in.
    pub file_name: &'static str,
    /// The full content of the document.
    pub content: &'static str,
}

/// Returns the starter guidance documents: one of practices and one threat
/// model. They are the same for every platform, because `rdm guidance` reads
/// them, not the agent host.
///
/// # Examples
///
/// ```
/// use rdm_ext_agent_config::generate_guidance_starters;
///
/// let names: Vec<_> = generate_guidance_starters()
///     .iter()
///     .map(|starter| starter.file_name)
///     .collect();
/// assert_eq!(names, ["practices.md", "threat-model.md"]);
/// ```
#[must_use]
pub fn generate_guidance_starters() -> Vec<GuidanceStarter> {
    vec![
        GuidanceStarter {
            file_name: "practices.md",
            content: include_str!("templates/guidance/practices.md"),
        },
        GuidanceStarter {
            file_name: "threat-model.md",
            content: include_str!("templates/guidance/threat-model.md"),
        },
    ]
}

/// The directory in which `glob`, a project's `guidance.documents`, matches
/// every new `.md` file: what precedes a final `*.md` or `**/*.md`, ending in
/// `/`, or empty for the repository's root.
///
/// `None` when the glob names no one such directory: it ends another way,
/// its last segment is more than the wildcard (`docs/rule-*.md`), or what
/// precedes it holds a wildcard of its own (`docs/*/*.md`).
///
/// # Examples
///
/// ```
/// use rdm_ext_agent_config::starter_directory;
///
/// assert_eq!(starter_directory("docs/guidance/*.md"), Some("docs/guidance/"));
/// assert_eq!(starter_directory("docs/rule-*.md"), None);
/// ```
#[must_use]
pub fn starter_directory(glob: &str) -> Option<&str> {
    let before = glob.strip_suffix("*.md")?;
    let directory = before.strip_suffix("**/").unwrap_or(before);
    let whole_segments = directory.is_empty() || directory.ends_with('/');
    let literal = !directory.contains(['*', '?', '[', ']', '{', '}', '\\']);
    (whole_segments && literal).then_some(directory)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glob_over_one_directory_names_it() {
        for (glob, directory) in [
            ("docs/guidance/*.md", "docs/guidance/"),
            ("rules/**/*.md", "rules/"),
            ("*.md", ""),
            ("**/*.md", ""),
        ] {
            assert_eq!(starter_directory(glob), Some(directory), "{glob}");
        }
    }

    #[test]
    fn a_glob_that_names_no_one_directory_has_none() {
        for glob in [
            "docs/rule-*.md",
            "docs/rule-**/*.md",
            "docs/**.md",
            "docs/*/*.md",
            "docs/**/x/*.md",
            "{docs,rules}/*.md",
            "docs/[ab]/*.md",
            "docs/?/*.md",
            "docs/a\\*/*.md",
            "docs/*/rules.md",
            "docs/rules.md",
            "docs/*.{md,txt}",
            "docs/**",
            "docs/",
        ] {
            assert_eq!(starter_directory(glob), None, "{glob}");
        }
    }
}
