//! Roadmap `phases` and `dependencies` are written as `rdm:` links, while a
//! roadmap spelling them as bare stems and slugs — or as a mix of both —
//! reads, lists and resolves exactly as before. Writing a link raises the
//! repo's `min_rdm_version` to the first release that reads links.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

struct Repo {
    dir: TempDir,
    state: TempDir,
}

impl Repo {
    /// A plan repo with roadmap `alpha` (three phases, depending on `beta`)
    /// and roadmap `beta` (one done phase), every write committed.
    fn seeded() -> Self {
        let repo = Repo {
            dir: TempDir::new().unwrap(),
            state: TempDir::new().unwrap(),
        };
        repo.ok(&["init"]);
        repo.ok(&["project", "create", "test", "--title", "Test"]);
        for slug in ["alpha", "beta"] {
            repo.ok(&[
                "roadmap",
                "create",
                slug,
                "--title",
                slug,
                "--body",
                "Road.",
                "--no-edit",
                "--project",
                "test",
            ]);
        }
        for (number, slug) in [("1", "first"), ("2", "second"), ("3", "third")] {
            repo.create_phase("alpha", number, slug);
        }
        repo.create_phase("beta", "1", "only");
        repo.ok(&[
            "phase",
            "update",
            "1",
            "--status",
            "done",
            "--no-edit",
            "--roadmap",
            "beta",
            "--project",
            "test",
        ]);
        repo.ok(&[
            "roadmap",
            "depend",
            "alpha",
            "--on",
            "beta",
            "--project",
            "test",
        ]);
        repo.ok(&["commit", "-m", "seed"]);
        repo
    }

    fn create_phase(&self, roadmap: &str, number: &str, slug: &str) {
        self.ok(&[
            "phase",
            "create",
            slug,
            "--title",
            slug,
            "--number",
            number,
            "--body",
            "Phase.",
            "--no-edit",
            "--roadmap",
            roadmap,
            "--project",
            "test",
        ]);
    }

    fn cmd(&self) -> Command {
        let mut cmd = Command::cargo_bin("rdm").unwrap();
        cmd.env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("RDM_FORMAT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env("RDM_SESSION", "cli-reference-links-test")
            .env("XDG_STATE_HOME", self.state.path())
            .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
            .arg("--root")
            .arg(self.dir.path());
        cmd
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.cmd().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "rdm {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    fn write(&self, rel: &str, content: &str) {
        fs::write(self.path(rel), content).unwrap();
    }

    /// Commits whatever the test edited by hand, outside rdm.
    fn git_commit_all(&self, message: &str) {
        git(self.dir.path(), &["add", "-A"]);
        git(self.dir.path(), &["commit", "-q", "-m", message]);
    }

    /// The paths in this session's uncommitted changeset.
    fn staged(&self) -> Vec<String> {
        let status: Value =
            serde_json::from_str(&self.ok(&["status", "--format", "json"])).unwrap();
        status["changes"]["user"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["path"].as_str().unwrap().to_string())
            .collect()
    }
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

const ALPHA: &str = "projects/test/roadmaps/alpha/roadmap.md";

/// Rewrites alpha's link entries as bare ones; `keep_links` names the
/// (1-based) `phases` entries left as links, and whether the dependency
/// stays a link.
fn respell(repo: &Repo, keep_links: &[usize], keep_dep_link: bool) {
    let content = repo.read(ALPHA);
    let mut index = 0;
    let respelled: String = content
        .lines()
        .map(|line| {
            if let Some(stem) = line.strip_prefix("- rdm:phase/alpha/") {
                index += 1;
                if !keep_links.contains(&index) {
                    return format!("- {stem}\n");
                }
            } else if let Some(slug) = line.strip_prefix("- rdm:roadmap/")
                && !keep_dep_link
            {
                return format!("- {slug}\n");
            }
            format!("{line}\n")
        })
        .collect();
    assert_eq!(index, 3, "{content}");
    assert_ne!(respelled, content);
    repo.write(ALPHA, &respelled);
}

/// The read-only commands whose output must not depend on the spelling.
fn read_matrix() -> Vec<Vec<&'static str>> {
    let mut matrix: Vec<Vec<&'static str>> = vec![
        vec!["roadmap", "list", "--project", "test"],
        vec!["roadmap", "list", "--format", "json", "--project", "test"],
        vec!["list", "--project", "test"],
        vec!["phase", "list", "--roadmap", "alpha", "--project", "test"],
        vec![
            "phase",
            "list",
            "--roadmap",
            "alpha",
            "--format",
            "json",
            "--project",
            "test",
        ],
        vec![
            "phase",
            "show",
            "2",
            "--roadmap",
            "alpha",
            "--project",
            "test",
        ],
        vec!["roadmap", "deps", "--project", "test"],
        vec![
            "phase",
            "show",
            "2",
            "--roadmap",
            "alpha",
            "--format",
            "json",
            "--project",
            "test",
        ],
        vec!["next", "--roadmap", "alpha", "--project", "test"],
        vec![
            "next",
            "--roadmap",
            "alpha",
            "--format",
            "json",
            "--project",
            "test",
        ],
        vec!["search", "second", "--project", "test"],
        vec!["tree", "--project", "test"],
        vec!["tree", "--format", "json", "--project", "test"],
    ];
    for format in ["human", "json", "markdown"] {
        matrix.push(vec![
            "roadmap",
            "show",
            "alpha",
            "--format",
            format,
            "--project",
            "test",
        ]);
    }
    matrix
}

fn run_matrix(repo: &Repo) -> Vec<String> {
    let dir = repo.dir.path().to_str().unwrap().to_string();
    read_matrix()
        .iter()
        .map(|args| repo.ok(args).replace(&dir, "<root>"))
        .collect()
}

/// `roadmap`'s phases as `phase list` reports them: number, stem, title.
fn phases_of(repo: &Repo, roadmap: &str) -> Vec<(u64, String, String)> {
    let json: Value = serde_json::from_str(&repo.ok(&[
        "phase",
        "list",
        "--roadmap",
        roadmap,
        "--format",
        "json",
        "--project",
        "test",
    ]))
    .unwrap();
    json.as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["number"].as_u64().unwrap(),
                p["stem"].as_str().unwrap().to_string(),
                p["title"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn alpha_phases(repo: &Repo) -> Vec<String> {
    phases_of(repo, "alpha")
        .into_iter()
        .map(|(_, stem, _)| stem)
        .collect()
}

/// The `phases` entries of a roadmap file, in frontmatter order.
fn frontmatter_phases(content: &str) -> Vec<String> {
    content
        .lines()
        .skip_while(|line| *line != "phases:")
        .skip(1)
        .take_while(|line| line.starts_with("- "))
        .map(|line| line["- ".len()..].to_string())
        .collect()
}

#[test]
fn rdm_writes_phases_and_dependencies_as_links_and_raises_min_rdm_version() {
    let repo = Repo::seeded();

    let alpha = repo.read(ALPHA);
    for entry in [
        "- rdm:phase/alpha/phase-1-first\n",
        "- rdm:phase/alpha/phase-2-second\n",
        "- rdm:phase/alpha/phase-3-third\n",
        "- rdm:roadmap/beta\n",
    ] {
        assert!(alpha.contains(entry), "{entry} missing from:\n{alpha}");
    }

    let config: toml::Table = repo.read("rdm.toml").parse().unwrap();
    let declared =
        rdm_core::config::parse_min_rdm_version(config["min_rdm_version"].as_str().unwrap())
            .unwrap();
    assert!(
        declared >= rdm_core::config::links_min_rdm_version(),
        "{declared}"
    );

    // The rdm that stamped the repo still opens it.
    repo.ok(&["roadmap", "list", "--project", "test"]);
}

#[test]
fn every_read_is_the_same_for_link_bare_and_mixed_spellings() {
    let linked = Repo::seeded();
    let bare = Repo::seeded();
    respell(&bare, &[], false);
    bare.git_commit_all("bare spelling");
    let mixed = Repo::seeded();
    respell(&mixed, &[1, 3], true);
    mixed.git_commit_all("mixed spelling");

    let expected = run_matrix(&linked);
    assert!(
        expected[8].contains("phase-1-first"),
        "next resolves the met dependency: {}",
        expected[8]
    );
    assert_eq!(run_matrix(&bare), expected, "bare spelling");
    assert_eq!(run_matrix(&mixed), expected, "mixed spelling");
}

#[test]
fn reads_never_respell_a_bare_repo_and_the_next_write_does() {
    let repo = Repo::seeded();
    respell(&repo, &[], false);
    // As a repo written before links: no declared minimum either.
    let config: String = repo
        .read("rdm.toml")
        .lines()
        .filter(|line| !line.starts_with("min_rdm_version"))
        .map(|line| format!("{line}\n"))
        .collect();
    repo.write("rdm.toml", &config);
    repo.git_commit_all("pre-link repo");
    let alpha_before = repo.read(ALPHA);

    run_matrix(&repo);
    assert_eq!(repo.read(ALPHA), alpha_before);
    assert_eq!(repo.read("rdm.toml"), config);
    assert_eq!(repo.staged(), Vec::<String>::new());

    repo.create_phase("alpha", "4", "fourth");
    let alpha = repo.read(ALPHA);
    assert!(
        alpha.contains("- rdm:phase/alpha/phase-1-first\n"),
        "{alpha}"
    );
    assert!(
        alpha.contains("- rdm:phase/alpha/phase-4-fourth\n"),
        "{alpha}"
    );
    assert!(alpha.contains("- rdm:roadmap/beta\n"), "{alpha}");
    assert_eq!(
        repo.read("rdm.toml"),
        format!(
            "min_rdm_version = \"{}\"\n{config}",
            rdm_core::config::links_min_rdm_version()
        )
    );
    let mut staged = repo.staged();
    staged.sort();
    assert!(staged.contains(&ALPHA.to_string()), "{staged:?}");
    assert!(staged.contains(&"rdm.toml".to_string()), "{staged:?}");
}

#[test]
fn removal_undepend_and_split_work_on_a_bare_spelled_roadmap() {
    let repo = Repo::seeded();
    respell(&repo, &[2], false);
    repo.git_commit_all("mostly bare spelling");

    repo.ok(&[
        "phase",
        "remove",
        "phase-1-first",
        "--roadmap",
        "alpha",
        "--project",
        "test",
    ]);
    let alpha = repo.read(ALPHA);
    assert!(!alpha.contains("phase-1-first"), "{alpha}");

    repo.ok(&[
        "roadmap",
        "undepend",
        "alpha",
        "--on",
        "beta",
        "--project",
        "test",
    ]);
    let alpha = repo.read(ALPHA);
    assert!(!alpha.contains("beta"), "{alpha}");

    repo.ok(&[
        "roadmap",
        "split",
        "alpha",
        "--phases",
        "phase-3-third",
        "--into",
        "gamma",
        "--title",
        "Gamma",
        "--depends-on",
        "--project",
        "test",
    ]);
    // Both phases keep their stems: the one left is renumbered in place.
    assert_eq!(alpha_phases(&repo), ["phase-2-second"]);
    let gamma = repo.read("projects/test/roadmaps/gamma/roadmap.md");
    assert!(
        gamma.contains("- rdm:phase/gamma/phase-3-third\n"),
        "{gamma}"
    );
    assert!(gamma.contains("- rdm:roadmap/alpha\n"), "{gamma}");
}

#[test]
fn split_of_a_mixed_spelled_roadmap_keeps_frontmatter_phase_order() {
    let repo = Repo::seeded();
    // Links at positions 1 and 3, a bare stem at 2.
    respell(&repo, &[1, 3], true);
    repo.git_commit_all("mixed spelling");

    repo.ok(&[
        "roadmap",
        "split",
        "alpha",
        "--phases",
        "phase-3-third",
        "phase-1-first",
        "--into",
        "gamma",
        "--title",
        "Gamma",
        "--project",
        "test",
    ]);

    // The extracted phases follow alpha's `phases` order, not the order
    // they were named in, and are renumbered from 1 under their own stems.
    assert_eq!(
        frontmatter_phases(&repo.read("projects/test/roadmaps/gamma/roadmap.md")),
        [
            "rdm:phase/gamma/phase-1-first",
            "rdm:phase/gamma/phase-3-third"
        ]
    );
    assert_eq!(
        phases_of(&repo, "gamma"),
        [
            (1, "phase-1-first".to_string(), "first".to_string()),
            (2, "phase-3-third".to_string(), "third".to_string()),
        ]
    );
    // The bare middle entry stays behind, renumbered in place and
    // re-spelled.
    assert_eq!(
        frontmatter_phases(&repo.read(ALPHA)),
        ["rdm:phase/alpha/phase-2-second"]
    );
    assert_eq!(
        phases_of(&repo, "alpha"),
        [(1, "phase-2-second".to_string(), "second".to_string())]
    );
}

#[test]
fn a_roadmap_write_into_a_repo_with_unparseable_rdm_toml_is_refused_and_writes_nothing() {
    let repo = Repo::seeded();
    let broken = format!("{}invalid = [\n", repo.read("rdm.toml"));
    repo.write("rdm.toml", &broken);
    repo.git_commit_all("break rdm.toml");
    let alpha_before = repo.read(ALPHA);

    let refusals: [&[&str]; 2] = [
        &[
            "roadmap",
            "create",
            "delta",
            "--title",
            "Delta",
            "--body",
            "Road.",
            "--no-edit",
            "--project",
            "test",
        ],
        &[
            "phase",
            "create",
            "fourth",
            "--title",
            "fourth",
            "--number",
            "4",
            "--body",
            "Phase.",
            "--no-edit",
            "--roadmap",
            "alpha",
            "--project",
            "test",
        ],
    ];
    for args in refusals {
        let out = repo.cmd().args(args).output().unwrap();
        assert!(!out.status.success(), "rdm {args:?} succeeded");
        let stderr = String::from_utf8_lossy(&out.stderr);
        for needle in [
            "refused to write the roadmap",
            "min_rdm_version",
            "rdm.toml",
            "rdm: links",
            "fix the TOML syntax in rdm.toml",
        ] {
            assert!(stderr.contains(needle), "{needle} missing from: {stderr}");
        }
    }

    assert!(!repo.path("projects/test/roadmaps/delta").exists());
    assert!(
        !repo
            .path("projects/test/roadmaps/alpha/phase-4-fourth.md")
            .exists()
    );
    assert_eq!(repo.read(ALPHA), alpha_before);
    assert_eq!(repo.read("rdm.toml"), broken);
    assert_eq!(repo.staged(), Vec::<String>::new());

    // A write that touches no roadmap works as before.
    repo.ok(&[
        "task",
        "create",
        "unaffected",
        "--title",
        "Unaffected",
        "--body",
        "Task.",
        "--no-edit",
        "--project",
        "test",
    ]);
    assert!(repo.path("projects/test/tasks/unaffected.md").exists());
}
