//! Integration tests for `rdm-measure fit-estimator`: the real binary over
//! plan repos and corpora built here, with a fake model server on this machine.

mod measure_support;
mod synthetic_history;
mod synthetic_items;

use std::path::{Path, PathBuf};
use std::process::Output;

use measure_support::{fails, json, ok, run, run_with, stderr, stdout};
use rdm_devtools::fake_scorer::{FakeModel, FakeScorer, Reply};
use rdm_devtools::measure::estimate_history::corpus::{CorpusItem, PlanSnapshot, to_jsonl};
use serde_json::{Value, json as value};
use synthetic_history::Job;
use synthetic_items::{item, tasks};

fn s(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

/// The word that makes the fake scorer call a text hard. No prompt has it.
const HARD: &str = "quagmire";

/// Scores a text by [`HARD`] and by its length, so that they vary. Those of a
/// decision model are fractions.
fn answer(fractions: bool) -> impl Fn(&str) -> Reply {
    move |text| {
        let hard = if text.contains(HARD) { 2.0 } else { 0.0 };
        let more = f64::from(u8::try_from(text.len() % 3).expect("small"));
        let part = if fractions { 0.137 } else { 0.0 };
        let score = |at_least: f64| (at_least + hard).min(5.0);
        Reply::Scores([
            score(1.0 + more) - part * more,
            score(2.0),
            5.0 - hard - more * (1.0 - part),
            score(1.0),
            3.0 - part,
        ])
    }
}

/// Runs `test` with a server for each kind of model, both at the same time.
fn with_each_kind(test: impl Fn(&FakeScorer) + Sync) {
    let servers = [
        FakeScorer::start(FakeModel::local("m:4b"), answer(false)),
        FakeScorer::start(FakeModel::decides("m:4b"), answer(true)),
    ];
    std::thread::scope(|scope| {
        for server in &servers {
            scope.spawn(|| test(server));
        }
    });
}

/// The files of one fit.
struct Files {
    dir: tempfile::TempDir,
}

impl Files {
    fn new() -> Self {
        let files = Self {
            dir: tempfile::tempdir().expect("tempdir"),
        };
        std::fs::create_dir(files.path("registry")).expect("registry");
        files.registry(&[]);
        files.labels(&value!({"orchard": "A", "harbour": "B", "quarry": "C"}));
        files
    }

    /// Commits a selection with `projects`: each a label and its group.
    fn registry(&self, projects: &[(&str, &str)]) {
        let none = value!({"rework": 0, "noRework": 0});
        let projects: Vec<Value> = projects
            .iter()
            .map(|(label, group)| {
                value!({"label": label, "group": group, "planning": none, "implementation": none})
            })
            .collect();
        let rule = value!({"minRework": 5, "minNoRework": 5, "tuningProjects": 2});
        let selection = value!({"rule": rule, "projects": projects});
        self.write("registry/heldout-projects.json", &selection.to_string());
    }

    fn labels(&self, labels: &Value) {
        self.write("projects.json", &labels.to_string());
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::write(&path, text).expect("write");
        path
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).expect(name)
    }

    fn corpus(&self, name: &str, items: &[CorpusItem]) -> PathBuf {
        self.write(name, &to_jsonl(items).expect("jsonl"))
    }

    /// Runs `fit-estimator` with `extra` arguments. It writes `out.json` and
    /// `report.md`.
    fn fit(&self, extra: &[&str]) -> Output {
        let args = self.args(extra);
        run(&args.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn args(&self, extra: &[&str]) -> Vec<String> {
        let of = |name: &str| s(&self.path(name)).to_owned();
        let mut args = vec!["fit-estimator".to_owned()];
        for (flag, name) in [
            ("--projects", "projects.json"),
            ("--registry", "registry"),
            ("--out", "out.json"),
            ("--report", "report.md"),
        ] {
            args.extend([flag.to_owned(), of(name)]);
        }
        args.extend(extra.iter().map(|a| (*a).to_owned()));
        args
    }

    /// The same with the scorer at `server` and the cache `cache.jsonl`.
    fn fit_with(&self, server: &FakeScorer, extra: &[&str]) -> Output {
        let (url, cache) = (server.url(), self.path("cache.jsonl"));
        let scorer = scorer(&url, s(&cache));
        self.fit(&[&scorer, extra].concat())
    }
}

/// The arguments for the model `m:4b` at `url`. Its memory is not measured,
/// because the process that has it is this test.
fn scorer<'a>(url: &'a str, cache: &'a str) -> [&'a str; 8] {
    [
        "--scorer",
        url,
        "--scorer-model",
        "m:4b",
        "--cache",
        cache,
        "--memory-cmd",
        "echo 5000000000",
    ]
}

/// `rework` items of `project` that were reworked in both stages and `clean`
/// that were not, all of them dev items. The texts of most of the first are
/// hard.
fn dev_items(project: &str, rework: usize, clean: usize) -> Vec<CorpusItem> {
    let mut items = tasks(project, rework, clean);
    for (n, item) in items.iter_mut().enumerate() {
        "dev".clone_into(&mut item.split);
        let hard = if n % 5 == 0 { n >= rework } else { n < rework };
        let word = if hard { HARD } else { "meadow" };
        item.pre_dispatch_body = format!("Job {n} by the {word}.{}", ".".repeat(n % 7));
        if let Some(plan) = &mut item.plan {
            plan.body = format!("Cross the {word} for job {n}.{}", ".".repeat(n % 7));
        }
    }
    items
}

#[test]
fn two_plan_repos_give_one_coefficients_file_and_a_report() {
    let repo = |kind: &str| {
        let texts: Vec<String> = (0..52)
            .map(|n| {
                let word = if n % 2 == 0 { HARD } else { "meadow" };
                format!("Tend the {kind} by the {word}, row {n}.")
            })
            .collect();
        let jobs: Vec<Job<'_>> = texts
            .iter()
            .enumerate()
            .map(|(n, body)| Job {
                slug: format!("tend-{kind}-row-{n}"),
                body,
                // Not every hard one, and some of the others.
                replanned: (n % 2 == 0) != (n % 10 < 2),
                reworked: (n % 2 == 0) != (n % 14 < 2),
            })
            .collect();
        synthetic_history::build_tasks(&jobs)
    };
    let (pears, plums) = (repo("pears"), repo("plums"));
    let repos = [
        format!("pears={}", s(pears.root())),
        format!("plums={}", s(plums.root())),
    ];
    // Both call their project by the same name.
    let project = synthetic_history::PROJECT;
    with_each_kind(|server| {
        let files = Files::new();
        files.labels(&value!({project: "P", (format!("plums/{project}")): "Q"}));
        let args = ["--plan-repo", &repos[0], "--plan-repo", &repos[1]];
        ok(&files.fit_with(server, &args));

        let made = json(&files.read("out.json"));
        assert_eq!(made["scorer"]["model"], "m:4b");
        let report = files.read("report.md");
        for target in ["planning", "implementation"] {
            let fitted = &made["targets"][target];
            assert!(
                fitted["weights"]["ambiguity"].as_f64() > Some(0.0),
                "{made}"
            );
            assert!(fitted["fit"]["items"].as_u64() > Some(60), "{made}");
            assert!(report.contains(&format!("## {target}\n")), "{report}");
        }
        // Each repo has a stratum of its own for each target.
        for stratum in ["| P/effort |", "| Q/effort |"] {
            assert!(report.matches(stratum).count() >= 2, "{report}");
        }
        assert!(report.contains("Peak memory: 5,000,000,000 bytes."));
        assert!(!report.contains(project) && !report.contains("row-"));
        assert!(!server.is_loaded());

        // Without the label for the other repo the two cannot be told apart.
        files.labels(&value!({project: "P"}));
        let e = fails(&files.fit_with(server, &args));
        assert!(
            e.contains("two sources have a project labelled \"P\""),
            "{e}"
        );
    });
}

#[test]
fn a_rerun_scores_only_what_is_new() {
    with_each_kind(|server| {
        let files = Files::new();
        let items = dev_items("orchard", 34, 36);
        let corpus = files.corpus("corpus.jsonl", &items);
        // One target is enough to see what is scored, and quicker.
        let one = ["--target", "implementation"];
        let args = [&["--corpus", s(&corpus)], &one[..]].concat();
        ok(&files.fit_with(server, &args));
        let first = files.read("out.json");
        assert_eq!(server.texts().len(), items.len());

        let printed = ok(&files.fit_with(server, &args));
        assert_eq!(files.read("out.json"), first);
        assert_eq!(server.texts().len(), items.len(), "{printed}");
        assert!(files.read("report.md").contains("Calls made: 0,"));

        // Another directory, with a copy of the cache.
        let elsewhere = Files::new();
        elsewhere.write("cache.jsonl", &files.read("cache.jsonl"));
        ok(&elsewhere.fit_with(server, &args));
        assert_eq!(elsewhere.read("out.json"), first);
        assert_eq!(server.texts().len(), items.len());

        let mut more = dev_items("harbour", 3, 3);
        for (n, item) in more.iter_mut().enumerate() {
            item.pre_dispatch_body = format!("Dredge berth {n}.");
            if let Some(plan) = &mut item.plan {
                plan.body = format!("Drain berth {n}.");
            }
        }
        let added = files.corpus("more.jsonl", &more);
        ok(&files.fit_with(server, &[&args[..], &["--corpus", s(&added)]].concat()));
        let texts = server.texts();
        let new = &texts[items.len()..];
        assert_eq!(new.len(), more.len());
        assert!(new.iter().all(|t| t.contains("berth")), "{new:?}");
    });
}

#[test]
fn too_few_items_give_a_report_and_no_coefficients() {
    let server = FakeScorer::start(FakeModel::local("m:4b"), answer(false));
    for (rework, clean) in [(29, 40), (40, 29)] {
        let files = Files::new();
        let corpus = files.corpus("corpus.jsonl", &dev_items("orchard", rework, clean));
        let e = fails(&files.fit_with(&server, &["--corpus", s(&corpus)]));
        assert!(e.contains("no target could be fitted"), "{e}");
        assert!(!files.path("out.json").exists());
        assert!(!files.path("cache.jsonl").exists());
        let why = format!(
            "**No coefficients**: {rework} usable items with rework and {clean} without, where at least 30 of each are needed."
        );
        assert_eq!(files.read("report.md").matches(&why).count(), 2);
        assert!(!e.contains("earlier"), "{e}");

        // Coefficients that are there already do not belong to this report.
        files.write("out.json", "earlier coefficients");
        let e = fails(&files.fit_with(&server, &["--corpus", s(&corpus)]));
        let left = "out.json is from an earlier fit, and was left as it was";
        assert!(e.contains(left), "{e}");
        assert_eq!(files.read("out.json"), "earlier coefficients");
        assert_eq!(server.requests().len(), 0, "nobody was asked anything");
    }

    let files = Files::new();
    let mut items = dev_items("orchard", 30, 30);
    let corpus = files.corpus("corpus.jsonl", &items);
    ok(&files.fit_with(&server, &["--corpus", s(&corpus)]));

    // Enough for one target only: it is fitted, and nothing is scored for the
    // other.
    let one_less = CorpusItem {
        pre_dispatch_body: items[0].pre_dispatch_body.clone(),
        split: "dev".to_owned(),
        ..item("orchard", &items[0].id, "dev", Some(1), None)
    };
    items[0] = one_less;
    let files = Files::new();
    let corpus = files.corpus("corpus.jsonl", &items);
    let before = server.texts().len();
    ok(&files.fit_with(&server, &["--corpus", s(&corpus)]));
    let targets = &json(&files.read("out.json"))["targets"];
    assert!(targets.get("planning").is_some() && targets.get("implementation").is_none());
    assert!(
        files
            .read("report.md")
            .contains("29 usable items with rework")
    );
    assert_eq!(server.texts().len() - before, items.len());

    let files = Files::new();
    let corpus = files.corpus("corpus.jsonl", &items);
    let args = ["--corpus", s(&corpus), "--target", "implementation"];
    fails(&files.fit_with(&server, &args));
    assert!(!files.path("out.json").exists());
    assert!(!files.read("report.md").contains("## planning"));
}

#[test]
fn an_address_off_this_machine_is_refused() {
    let files = Files::new();
    for address in [
        "http://203.0.113.7:11434",
        "http://ollama.example.test:11434",
        "http://127.0.0.1.example.test:11434",
        "http://user@127.0.0.1:11434",
        "https://127.0.0.1:11434",
    ] {
        let cache = files.path("cache.jsonl");
        // The plan repo does not exist, and is not looked for.
        let args = [
            &scorer(address, s(&cache))[..],
            &["--plan-repo", "p=/nowhere"],
        ]
        .concat();
        let e = fails(&files.fit(&args));
        assert!(!e.contains("nowhere"), "{address}: {e}");
        assert!(!files.path("report.md").exists());
    }
}

#[test]
fn a_remote_model_is_refused() {
    let host = || Some("https://models.example.test".to_owned());
    for kind in [FakeModel::local, FakeModel::decides] {
        let in_show = FakeModel {
            remote_in_show: host(),
            ..kind("m:4b")
        };
        let in_tags = FakeModel {
            remote_in_tags: host(),
            ..kind("m:4b")
        };
        for model in [in_show, in_tags] {
            let server = FakeScorer::start(model, answer(false));
            let files = Files::new();
            let corpus = files.corpus("corpus.jsonl", &dev_items("orchard", 30, 30));
            let e = fails(&files.fit_with(&server, &["--corpus", s(&corpus)]));
            assert!(e.contains("remote"), "{e}");
            assert_eq!(server.texts(), [""; 0]);
            assert!(!files.path("out.json").exists());
        }
        let server = FakeScorer::start(kind("m:cloud"), answer(false));
        let files = Files::new();
        let corpus = files.corpus("corpus.jsonl", &dev_items("orchard", 30, 30));
        let (url, cache) = (server.url(), files.path("cache.jsonl"));
        let mut args = scorer(&url, s(&cache)).to_vec();
        args[3] = "m:cloud";
        args.extend(["--corpus", s(&corpus)]);
        fails(&files.fit(&args));
        assert_eq!(server.requests().len(), 0, "its name is enough");
    }
}

#[test]
fn a_proxy_of_the_environment_sees_nothing() {
    let proxy = FakeScorer::start(FakeModel::local("m:4b"), answer(false));
    let server = FakeScorer::start(FakeModel::local("m:4b"), answer(false));
    let files = Files::new();
    let corpus = files.corpus("corpus.jsonl", &dev_items("orchard", 30, 30));
    let (url, cache) = (server.url(), files.path("cache.jsonl"));
    let args = [&scorer(&url, s(&cache))[..], &["--corpus", s(&corpus)]].concat();
    let args = files.args(&args);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let to = proxy.url();
    let env = ["HTTP_PROXY", "http_proxy", "ALL_PROXY"].map(|name| (name, to.as_str()));
    ok(&run_with(&args, &env));
    assert_eq!(proxy.requests().len(), 0);
    assert_eq!(server.texts().len(), 120);
}

#[test]
fn held_out_items_and_projects_are_never_sent() {
    let server = FakeScorer::start(FakeModel::local("m:4b"), answer(false));
    let files = Files::new();
    files.registry(&[("A", "tuning"), ("B", "held-out"), ("C", "left-out")]);
    let mut items = dev_items("orchard", 34, 34);
    for at in [0, 60] {
        let held = &mut items[at];
        "heldout".clone_into(&mut held.split);
        held.pre_dispatch_body = "A sealed letter.".to_owned();
        if let Some(plan) = &mut held.plan {
            plan.body = "A sealed envelope.".to_owned();
        }
        held.recorded_difficulty = Some("hard".to_owned());
    }
    // The project `mill` has no label.
    for project in ["harbour", "quarry", "mill"] {
        for mut item in dev_items(project, 30, 30) {
            item.pre_dispatch_body = format!("A sealed crate, {}.", item.id);
            items.push(item);
        }
    }
    let corpus = files.corpus("corpus.jsonl", &items);
    let args = ["--corpus", s(&corpus), "--compare-recorded"];
    ok(&files.fit_with(&server, &args));
    let texts = server.texts();
    assert_eq!(texts.len(), 2 * 66);
    assert!(texts.iter().all(|t| !t.contains("sealed")));
    let report = files.read("report.md");
    assert!(report.contains("nothing to compare with"), "{report}");
}

#[test]
fn a_comparison_with_carried_difficulties_changes_no_coefficient() {
    let server = FakeScorer::start(FakeModel::local("m:4b"), answer(false));
    let files = Files::new();
    let mut items = dev_items("orchard", 34, 34);
    items.extend(
        dev_items("harbour", 8, 8)
            .into_iter()
            .enumerate()
            .map(|(n, item)| CorpusItem {
                split: "heldout".to_owned(),
                pre_dispatch_body: format!("Berth {n} is a {HARD}."),
                plan: item.plan.clone().map(|plan| PlanSnapshot {
                    body: format!("Dredge berth {n}."),
                    ..plan
                }),
                recorded_difficulty: Some(["easy", "hard"][n % 2].to_owned()),
                ..item
            }),
    );
    let corpus = files.corpus("corpus.jsonl", &items);
    let args = ["--corpus", s(&corpus), "--target", "implementation"];
    ok(&files.fit_with(&server, &args));
    let without = files.read("out.json");
    assert!(!files.read("report.md").contains("decides nothing"));
    assert_eq!(server.texts().len(), 68);

    ok(&files.fit_with(&server, &[&args[..], &["--compare-recorded"]].concat()));
    assert_eq!(files.read("out.json"), without);
    let report = files.read("report.md");
    let said = "**This decides nothing.** 16 held-out items of projects that the study does not have, 8 with rework.";
    assert_eq!(report.matches(said).count(), 1, "{report}");
    assert_eq!(server.texts().len(), 68 + 16);
}

#[test]
fn scores_made_elsewhere_give_the_same_formula() {
    let server = FakeScorer::start(FakeModel::local("m:4b"), answer(false));
    let files = Files::new();
    let corpus = files.corpus("corpus.jsonl", &dev_items("orchard", 34, 34));
    let args = ["--corpus", s(&corpus), "--target", "implementation"];
    ok(&files.fit_with(&server, &args));
    let first = files.read("out.json");
    let asked = server.requests().len();

    let scores = files.path("cache.jsonl");
    ok(&files.fit(&[&args[..], &["--scores", s(&scores)]].concat()));
    assert_eq!(files.read("out.json"), first);
    assert_eq!(server.requests().len(), asked);

    let o = files.fit(&["--plan-repo", "p=/nowhere", "--scores", s(&scores)]);
    assert!(fails(&o).contains("cannot be used with"), "{}", stderr(&o));
}

#[test]
fn the_out_of_fold_levels_are_ratings_of_the_corpus() {
    let server = FakeScorer::start(FakeModel::decides("m:4b"), answer(true));
    let files = Files::new();
    let corpus = files.corpus("corpus.jsonl", &dev_items("orchard", 34, 34));
    let out = files.path("ratings.jsonl");
    ok(&files.fit_with(&server, &["--corpus", s(&corpus), "--out-of-fold", s(&out)]));
    let lines = files.read("ratings.jsonl");
    assert_eq!(lines.lines().count(), 2 * 68);
    let first = json(lines.lines().next().expect("a rating"));
    // Its own name, which the corpus has, and not its label.
    assert_eq!(first["project"], "orchard");
    assert_eq!(first["targets"], value!(["planning"]));
}

#[test]
fn a_run_that_fails_is_stopped_and_goes_on_later() {
    let files = Files::new();
    let corpus = files.corpus("corpus.jsonl", &dev_items("orchard", 34, 34));
    let args = ["--corpus", s(&corpus)];
    let broken = FakeScorer::start(FakeModel::local("m:4b"), |_| {
        Reply::Status(500, "out of memory".to_owned())
    });
    let o = files.fit_with(&broken, &args);
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    assert_eq!(stdout(&o), "");
    assert_eq!(broken.texts().len(), 8);
    assert!(!broken.is_loaded());
    assert!(!files.path("out.json").exists() && !files.path("report.md").exists());

    let mended = FakeScorer::start(FakeModel::local("m:4b"), answer(false));
    ok(&files.fit_with(&mended, &args));
    assert_eq!(mended.texts().len(), 2 * 68);
}
