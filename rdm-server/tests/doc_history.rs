//! The history of a document at `?view=history` of its generic page, over
//! the test extensions' kinds and a real git plan repo: the commits that
//! changed it, each with its diff, in JSON, HAL and HTML. The first-party
//! kinds, and the project pages' links to it, are tested in
//! `rdm-cli/tests/web/history.rs`; what an entry holds, in
//! `rdm-host/tests/doc_history.rs`.

mod support;

use std::path::Path;

use rdm_kernel::store::Store;
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::Response;
use serde_json::{Value, json};
use support::git_test_support::{git, git_command};
use support::server::{Server, header};
use tempfile::TempDir;

const JSON: &str = "application/json";
const HAL: &str = "application/hal+json";
const HTML: &str = "text/html";
const ALL: [&str; 3] = [JSON, HAL, HTML];

/// The generic page of note `first`, its history and its file.
const NOTE: &str = "/projects/demo/docs/note/first";
const HISTORY: &str = "/projects/demo/docs/note/first?view=history";
const FILE: &str = "projects/demo/notes/first.md";

/// A served plan repo whose files the test writes and commits itself.
struct Repo(Server);

impl Repo {
    async fn start() -> Repo {
        Repo(Server::start(support::host()).await)
    }

    fn root(&self) -> &Path {
        self.0.dir.path()
    }

    /// Writes `text` to `file` and commits it at `at` with the summary
    /// `summary`, returning the commit's id.
    fn commit(&self, file: &str, text: impl AsRef<[u8]>, summary: &str, at: &str) -> String {
        self.write(file, text);
        self.commit_all(summary, at)
    }

    fn write(&self, file: &str, text: impl AsRef<[u8]>) {
        let path = self.root().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn commit_all(&self, summary: &str, at: &str) -> String {
        git(self.root(), &["add", "-A"]);
        let committed = git_command()
            .args(["commit", "-q", "-m", summary])
            .env("GIT_COMMITTER_DATE", at)
            .current_dir(self.root())
            .output()
            .unwrap();
        assert!(committed.status.success(), "{committed:?}");
        self.git(&["rev-parse", "HEAD"]).trim().to_string()
    }

    fn git(&self, args: &[&str]) -> String {
        String::from_utf8(git(self.root(), args).stdout).unwrap()
    }

    async fn get(&self, path: &str, accept: &str, status: u16) -> Response {
        let answer = self.0.get(path, accept).await;
        assert_eq!(answer.status(), status, "{path} as {accept}");
        let content_type = header(&answer, "content-type").unwrap();
        let expected = if status == 200 {
            accept
        } else {
            "application/problem+json"
        };
        assert!(content_type.starts_with(expected), "{path}: {content_type}");
        answer
    }

    async fn json(&self, path: &str, accept: &str) -> Value {
        self.get(path, accept, 200).await.json().await.unwrap()
    }

    async fn html(&self, path: &str) -> String {
        self.get(path, HTML, 200).await.text().await.unwrap()
    }

    /// The detail of the problem `path` answers with `status`.
    async fn problem(&self, path: &str, accept: &str, status: u16) -> String {
        let problem: Value = self.get(path, accept, status).await.json().await.unwrap();
        assert_eq!(problem["status"], status);
        problem["detail"].as_str().unwrap().to_string()
    }
}

/// A note titled `title` with `body`.
fn note(title: &str, body: &str) -> String {
    format!("---\ntitle: {}\nstatus: open\n---\n{body}", json!(title))
}

/// The hrefs under relation `rel` of a HAL resource, one link or many.
fn hrefs(hal: &Value, rel: &str) -> Vec<String> {
    let links = &hal["_links"][rel];
    let one = std::slice::from_ref(links);
    let links = links.as_array().map_or(one, Vec::as_slice);
    let hrefs = links.iter().filter_map(|link| link["href"].as_str());
    hrefs.map(str::to_string).collect()
}

/// `key` of every revision of the history `page`.
fn each(page: &Value, key: &str) -> Vec<String> {
    let revisions = page["revisions"].as_array().unwrap();
    let values = revisions.iter().map(|revision| revision[key].as_str());
    values.map(|value| value.unwrap().to_string()).collect()
}

/// Asserts that `html` has each of `parts`, in that order.
fn assert_in_order(html: &str, parts: &[&str]) {
    let mut rest = html;
    for part in parts {
        let (_, after) = rest
            .split_once(part)
            .unwrap_or_else(|| panic!("no `{part}` in what is left of {html}"));
        rest = after;
    }
}

#[tokio::test]
async fn an_extension_s_kinds_have_a_history_in_json_hal_and_html() {
    let repo = Repo::start().await;
    // A section may itself be called `history`.
    for (kind, id, file) in [
        ("note", "first", FILE),
        (
            "section",
            "first/intro",
            "projects/demo/sections/first/intro.md",
        ),
        (
            "section",
            "first/history",
            "projects/demo/sections/first/history.md",
        ),
    ] {
        let add = format!("Add {id}");
        let edit = format!("Edit {id}");
        let old = repo.commit(file, note(id, "One.\n"), &add, "2026-03-01T23:30:00-05:00");
        let new = repo.commit(file, note(id, "Two.\n"), &edit, "2026-04-05T12:00:00Z");

        let page = format!("/projects/demo/docs/{kind}/{id}");
        let path = format!("{page}?view=history");
        let json = repo.json(&path, JSON).await;
        let input = json!({ "project": "demo", "kind": kind, "id": id });
        let called = repo.0.post("/ops/doc.history", &input).await;
        let called: Value = called.json().await.unwrap();
        assert_eq!(json, called["output"], "{path}");
        assert_eq!(each(&json, "sha"), [new.as_str(), old.as_str()]);
        assert_eq!(each(&json, "summary"), [edit.as_str(), add.as_str()]);
        assert_eq!(
            each(&json, "committed_at"),
            ["2026-04-05T12:00:00Z", "2026-03-02T04:30:00Z"]
        );
        let diffs = each(&json, "diff");
        assert!(diffs[0].ends_with(" ---\n-One.\n+Two.\n"), "{}", diffs[0]);
        assert!(diffs[1].starts_with("@@ -0,0 +1,5 @@\n"), "{}", diffs[1]);

        let hal = repo.json(&path, HAL).await;
        assert_eq!(hal["revisions"], json["revisions"]);
        assert_eq!(hrefs(&hal, "self"), [path.as_str()]);
        assert_eq!(hrefs(&hal, "rdm:document"), [page.as_str()]);
        let collection = format!("/projects/demo/docs/{kind}");
        assert_eq!(hrefs(&hal, "collection"), [collection]);
        let at = [format!("{page}?at={new}"), format!("{page}?at={old}")];
        assert_eq!(hrefs(&hal, "rdm:revision"), at);
        assert_eq!(hal["_links"]["rdm:revision"][0]["title"], new);
        assert!(hrefs(&hal, "next").is_empty());
        for (href, body) in at.iter().zip(["Two.\n", "One.\n"]) {
            assert_eq!(repo.json(href, JSON).await["body"], body, "{href}");
        }

        let html = repo.html(&path).await;
        assert_in_order(
            &html,
            &[
                &format!(">{edit}</h2>"),
                "<time datetime=\"2026-04-05T12:00:00Z\">2026-04-05 12:00:00 UTC</time>",
                &format!("<a href=\"{}\"><code>{}</code></a>", at[0], &new[..7]),
                "<span class=\"diff-removed\">-One.\n</span><span class=\"diff-added\">+Two.\n</span>",
                &format!(">{add}</h2>"),
                "<time datetime=\"2026-03-02T04:30:00Z\">2026-03-02 04:30:00 UTC</time>",
                &format!("<a href=\"{}\"><code>{}</code></a>", at[1], &old[..7]),
                "<span class=\"diff-hunk\">@@ -0,0 +1,5 @@\n</span><span class=\"diff-added\">+---\n",
            ],
        );

        // The document links to its history.
        let hal = repo.json(&page, HAL).await;
        assert_eq!(hrefs(&hal, "rdm:history"), [path.as_str()]);
        let html = repo.html(&page).await;
        let link = format!("<a href=\"{path}\">History</a>");
        assert!(html.contains(&link), "{html}");
    }
}

/// The lines of `diff` that have `sign` or none: one side of the document,
/// when the diff covers all of it.
fn side(diff: &str, sign: char) -> String {
    diff.split_inclusive('\n')
        .filter_map(|line| line.strip_prefix([' ', sign]))
        .collect()
}

#[tokio::test]
async fn the_diffs_chain_across_a_merge() {
    let repo = Repo::start().await;
    // The title changes with the body, so every diff covers the document.
    let text = |line: &str| note(line, &format!("{line}\n"));
    let at = |second: u32| format!("2026-03-01T12:00:{second:02}Z");
    repo.commit(FILE, text("base"), "Base", &at(1));
    let main = repo.git(&["branch", "--show-current"]).trim().to_string();
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.commit(FILE, text("side 1"), "Side 1", &at(2));
    repo.commit(FILE, text("side 2"), "Side 2", &at(4));
    repo.git(&["checkout", "-q", &main]);
    repo.commit(FILE, text("main 1"), "Main 1", &at(3));
    repo.commit(FILE, text("main 2"), "Main 2", &at(5));
    // It conflicts; what is committed is neither side's.
    let merge = git_command()
        .args(["merge", "side"])
        .current_dir(repo.root())
        .output()
        .unwrap();
    assert!(!merge.status.success(), "{merge:?}");
    repo.commit(FILE, text("both"), "Merge", &at(6));
    repo.commit(FILE, text("after"), "After", &at(7));

    let page = repo.json(HISTORY, JSON).await;
    let shas = each(&page, "sha");
    let logged = repo.git(&["log", "--format=%H", "--", FILE]);
    assert_eq!(shas, logged.lines().collect::<Vec<_>>());
    assert_eq!(shas.len(), 7);

    let mut texts: Vec<String> = shas
        .iter()
        .map(|sha| repo.git(&["show", &format!("{sha}:{FILE}")]))
        .collect();
    texts.push(String::new());
    for (at, diff) in each(&page, "diff").iter().enumerate() {
        assert_eq!(side(diff, '+'), texts[at], "{diff}");
        assert_eq!(side(diff, '-'), texts[at + 1], "{diff}");
    }
}

#[tokio::test]
async fn html_and_script_are_shown_as_text() {
    let repo = Repo::start().await;
    let script = "<script>alert(1)</script>";
    let image = "<img src=x onerror=\"alert(2)\">";
    let texts = [
        note(script, &format!("{image} one\n{script} stays\n")),
        note(script, &format!("{image} two\n{script} stays\n")),
        // Its frontmatter does not read.
        format!("---\n{script}: [\n---\n{image}\n"),
    ];
    for (n, text) in texts.iter().enumerate() {
        let summary = format!("{n} {script}{image}");
        repo.commit(
            FILE,
            text,
            &summary,
            &format!("2026-03-0{}T12:00:00Z", n + 1),
        );
    }

    let html = repo.html(HISTORY).await;
    let page = html.split_once("<main").unwrap().1;
    let page = page.split_once("</main>").unwrap().0;
    assert!(!page.contains("<script"), "{page}");
    assert!(!page.contains("<img"), "{page}");
    let script = "&#60;script&#62;alert(1)&#60;/script&#62;";
    let image = "&#60;img src=x onerror=&#34;alert(2)&#34;&#62;";
    for (n, _) in texts.iter().enumerate() {
        let summary = format!(">{n} {script}{image}</h2>");
        assert!(page.contains(&summary), "{summary}: {page}");
    }
    let runs = |class: &str| -> String {
        page.split(&format!("<span class=\"{class}\">"))
            .skip(1)
            .map(|run| run.split_once("</span>").unwrap().0)
            .collect()
    };
    assert!(runs("diff-added").contains(&format!("+{image} two\n")));
    assert!(runs("diff-removed").contains(&format!("-{image} one\n")));
    assert!(runs("diff-context").contains(&format!(" {script} stays\n")));
    assert!(page.contains("cannot be read as this commit left it"));
}

#[tokio::test]
async fn a_revision_that_is_not_utf_8_is_listed_with_its_diff() {
    let repo = Repo::start().await;
    let bad = [&note("First", "")[..], "caf"].concat();
    let bad = [bad.as_bytes(), b"\xe9\n"].concat();
    repo.commit(FILE, note("First", "cafe\n"), "Add", "2026-03-01T12:00:00Z");
    repo.commit(FILE, &bad, "Spoil", "2026-03-02T12:00:00Z");

    // While it is the newest, it is the document as it was committed.
    let page = repo.json(HISTORY, JSON).await;
    assert_eq!(page["uncommitted"], false);
    let spoiled = "-cafe\n+caf\u{fffd}\n";
    let diffs = each(&page, "diff");
    assert!(diffs[0].ends_with(spoiled), "{}", diffs[0]);

    repo.commit(
        FILE,
        note("First", "café\n"),
        "Mend",
        "2026-03-03T12:00:00Z",
    );
    let page = repo.json(HISTORY, JSON).await;
    assert_eq!(page["uncommitted"], false);
    let diffs = each(&page, "diff");
    assert_eq!(diffs.len(), 3);
    assert!(diffs[0].ends_with("-caf\u{fffd}\n+café\n"), "{}", diffs[0]);
    assert!(diffs[1].ends_with(spoiled), "{}", diffs[1]);

    // The same bytes again, over a text that has none such.
    repo.write(FILE, &bad);
    assert_eq!(repo.json(HISTORY, JSON).await["uncommitted"], true);
    assert!(repo.html(HISTORY).await.contains("+caf\u{fffd}\n"));
}

#[tokio::test]
async fn what_is_not_committed_is_said() {
    let repo = Repo::start().await;
    let badge = "badge-uncommitted\">";
    repo.write(FILE, note("First", "One.\n"));
    let html = repo.html(HISTORY).await;
    assert!(html.contains("No commit has this document yet."), "{html}");
    assert!(html.contains(badge), "{html}");

    repo.commit_all("Add", "2026-03-01T12:00:00Z");
    assert!(!repo.html(HISTORY).await.contains(badge));
    repo.write(FILE, note("First", "Two.\n"));
    let html = repo.html(HISTORY).await;
    assert!(html.contains(badge), "{html}");
    assert!(!html.contains("Two."), "{html}");
}

#[tokio::test]
async fn a_deleted_document_still_has_its_history() {
    let repo = Repo::start().await;
    let added = repo.commit(FILE, note("First", "One.\n"), "Add", "2026-03-01T12:00:00Z");
    std::fs::remove_file(repo.root().join(FILE)).unwrap();
    repo.commit_all("Remove", "2026-03-02T12:00:00Z");

    repo.get(NOTE, HTML, 404).await;
    let hal = repo.json(HISTORY, HAL).await;
    assert_eq!(hal["path"], Value::Null);
    assert!(hrefs(&hal, "rdm:document").is_empty(), "{hal}");
    // Only the revision that has the document has a page.
    let at = format!("{NOTE}?at={added}");
    assert_eq!(hrefs(&hal, "rdm:revision"), [at.as_str()]);
    let html = repo.html(HISTORY).await;
    assert!(html.contains("This document no longer exists."), "{html}");
    assert!(html.contains("This commit removed the document."), "{html}");
    assert!(!html.contains(&format!("href=\"{NOTE}\"")), "{html}");
    repo.html(&at).await;
}

#[tokio::test]
async fn older_revisions_are_on_further_pages() {
    let repo = Repo::start().await;
    let mut shas: Vec<String> = (0..22)
        .map(|n| {
            let text = note("First", &format!("{n}\n"));
            repo.commit(FILE, text, &format!("Commit {n}."), "2026-03-01T12:00:00Z")
        })
        .collect();
    shas.reverse();

    let html = repo.html(HISTORY).await;
    let (before, _) = html
        .split_once("\" rel=\"next\">Older revisions</a>")
        .unwrap();
    let (_, href) = before.rsplit_once("href=\"").unwrap();
    let href = href.replace("&#38;", "&");
    assert_eq!(href, format!("{HISTORY}&before={}", shas[19]));
    let hal = repo.json(HISTORY, HAL).await;
    assert_eq!(hrefs(&hal, "next"), [href.as_str()]);
    assert_eq!(each(&hal, "sha"), shas[..20]);

    let html = repo.html(&href).await;
    assert_in_order(&html, &["Commit 1.</h2>", "Commit 0.</h2>"]);
    assert!(!html.contains("Commit 2."), "{html}");
    assert!(!html.contains("Older revisions"), "{html}");
    let hal = repo.json(&href, HAL).await;
    assert_eq!(hrefs(&hal, "self"), [href.as_str()]);
    assert_eq!(each(&hal, "sha"), shas[20..]);

    let end = repo.html(&format!("{HISTORY}&before={}", shas[21])).await;
    assert!(end.contains("There are no older revisions."), "{end}");
}

#[tokio::test]
async fn a_history_that_cannot_be_asked_for_is_refused() {
    let repo = Repo::start().await;
    let sha = repo.commit(FILE, note("First", ""), "Add", "2026-03-01T12:00:00Z");
    for (path, status) in [
        (format!("{NOTE}?view=diff"), 400),
        (format!("{NOTE}?view=history&at={sha}"), 400),
        (format!("{NOTE}?before={sha}"), 400),
        // The commit is not one of the note's, whatever git makes of it.
        (format!("{HISTORY}&before=HEAD"), 400),
        (format!("{HISTORY}&before=--all"), 400),
        ("/projects/demo/docs/note/a/b?view=history".to_string(), 400),
        (
            "/projects/demo/docs/note/nope?view=history".to_string(),
            404,
        ),
        ("/projects/demo/docs/widget/x?view=history".to_string(), 404),
    ] {
        for accept in ALL {
            let detail = repo.problem(&path, accept, status).await;
            assert!(!detail.is_empty(), "{path}");
        }
    }
    // Nor is a revision to read the document at ever an option of git's.
    repo.problem(&format!("{NOTE}?at=--all"), JSON, 404).await;
}

#[tokio::test]
async fn a_wildcard_in_the_address_names_no_other_document() {
    let repo = Repo::start().await;
    repo.commit(FILE, note("First", ""), "Add", "2026-03-01T12:00:00Z");
    for page in [
        "/projects/*/docs/note/first",
        "/projects/%2A/docs/note/%2A",
        "/projects/dem%3F/docs/note/first",
        "/projects/demo/docs/note/*",
        "/projects/demo/docs/note/f%5Bi%5Drst",
        "/projects/demo/docs/note/firs%3F",
    ] {
        for accept in ALL {
            let path = format!("{page}?view=history");
            repo.problem(&path, accept, 404).await;
        }
    }

    // A document that is named so has its own history alone.
    let own = "projects/demo/notes/f[i]rst.md";
    let added = repo.commit(own, note("Own", ""), "Add its own", "2026-03-02T12:00:00Z");
    let path = "/projects/demo/docs/note/f%5Bi%5Drst?view=history";
    assert_eq!(each(&repo.json(path, JSON).await, "sha"), [added]);
    assert_eq!(each(&repo.json(HISTORY, JSON).await, "summary"), ["Add"]);
}

#[tokio::test]
async fn a_repository_without_a_commit_has_no_history() {
    let bare = TempDir::new().unwrap();
    let mut store = GitStore::init(bare.path()).unwrap();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    Store::commit(&mut store).unwrap();
    let root = bare.path().to_path_buf();
    let server = Server::start_with(support::host(), |state| AppState {
        plan_root: root,
        ..state
    })
    .await;
    let repo = Repo(server);
    let file = bare.path().join(FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, note("First", "")).unwrap();

    for accept in ALL {
        let detail = repo.problem(HISTORY, accept, 404).await;
        assert!(detail.contains("no history available"), "{detail}");
    }
    let hal = repo.json(NOTE, HAL).await;
    assert!(hrefs(&hal, "rdm:history").is_empty(), "{hal}");
    let html = repo.html(NOTE).await;
    assert!(!html.contains("view=history"), "{html}");
}
