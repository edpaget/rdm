//! An invented plan repo for the estimator-history tests: every item, plan,
//! review and run of project [`PROJECT`] is made up here, and committed at a
//! fixed time. What it is for:
//! docs/estimator-history-eval.md#the-synthetic-fixtures.
//!
//! What a run cost is in the hand-written
//! `tests/fixtures/estimate-history/dispatch-index.jsonl`, whose units are
//! those of [`runs`].

#![allow(
    dead_code,
    reason = "each test binary that includes this uses a part of it"
)]

use std::path::Path;

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{Difficulty, Effort, Priority, ReviewTarget};
use rdm_ext_plans::model::{Plan, PlanStatus};
use rdm_ext_reviews::model::{Review, ReviewState, Verdict};
use rdm_ext_roadmaps::model::{Phase, PhaseStatus, Roadmap};
use rdm_ext_runs::model::{Run, RunDriver, RunRound, RunStatus, RunTarget, RunUnit};
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_kernel::Timestamp;
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::store::Store;
use rdm_store_git::GitStore;
use tempfile::TempDir;

use crate::measure_support::git_test_support::{git, git_command};

/// The one project of the repo.
pub const PROJECT: &str = "sample-orchard";

const ROADMAPS: [(&str, &str, &[&str]); 3] = [
    (
        "drip-lines",
        "Drip lines for the lower beds",
        &["phase-1-lay-the-main-pipe", "phase-2-fit-the-valve-timer"],
    ),
    (
        "frost-alarm",
        "A frost alarm for the pear trees",
        &[
            "phase-1-read-the-thermometer",
            "phase-2-ring-the-bell",
            "phase-3-silence-the-bell",
        ],
    ),
    (
        "harvest-ledger",
        "A ledger of the harvest",
        &[
            "phase-1-weigh-the-crates",
            "phase-2-price-the-pears",
            "phase-3-print-the-labels",
            "phase-4-count-the-ladders",
            "phase-5-book-the-cart",
            "phase-6-seal-the-cider",
        ],
    ),
];

/// The built plan repo.
pub struct History {
    dir: TempDir,
    commits: Vec<String>,
}

impl History {
    /// Where the plan repo is.
    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    /// `text` with each commit id replaced by its label, `commit-<n>`. The
    /// ids change whenever rdm writes a document differently; which commit is
    /// meant does not.
    pub fn relabel(&self, text: &str) -> String {
        self.commits
            .iter()
            .enumerate()
            .fold(text.to_owned(), |text, (i, sha)| {
                text.replace(sha, &format!("commit-{:02}", i + 1))
            })
    }
}

/// Builds the repo. The items are in the order of their dates, one a day.
pub fn build() -> History {
    let mut h = Builder::new();
    pre_tier(&mut h);
    tier(&mut h);
    effort(&mut h);
    left_out(&mut h);
    h.day("2026-10-30");
    runs(&mut h);
    h.commit("08:00");
    History {
        dir: h.dir,
        commits: h.commits,
    }
}

/// A finished task of [`build_tasks`].
pub struct Job<'a> {
    /// Its slug.
    pub slug: String,
    /// What it asks for.
    pub body: &'a str,
    /// Whether its plan was sent back once.
    pub replanned: bool,
    /// Whether its change was sent back once.
    pub reworked: bool,
}

/// Builds a repo in which `jobs` were all worked on at the same time, so that
/// many of them take few commits. They belong to the `effort` era.
pub fn build_tasks(jobs: &[Job<'_>]) -> History {
    let mut h = Builder::new();
    h.day("2026-10-05");
    let plan_of = |job: &Job<'_>| format!("{}-plan", job.slug);
    let items: Vec<ItemRef> = jobs
        .iter()
        .map(|job| {
            let title = job.slug.replace('-', " ");
            h.write_task(&job.slug, &title, job.body, TaskStatus::Open)
        })
        .collect();
    h.commit("08:00");
    let status_of_all = |h: &mut Builder, status: &str, clock: &str| {
        let today = h.date();
        for item in &items {
            h.edit(item, Some((status, today)), None);
        }
        h.commit(clock);
    };
    status_of_all(&mut h, "in-progress", "08:30");
    for (job, item) in jobs.iter().zip(&items) {
        let text = format!("Do it by hand: {}", job.body);
        h.write_plan(&plan_of(job), item, None, PlanStatus::Approved, &text);
    }
    h.commit("08:45");
    for job in jobs {
        let plan = plan_of(job);
        let (back, fine) = (Verdict::RequestChanges, Verdict::Approve);
        for (of, kind, first, second, sent_back) in [
            (
                Reviewed::Plan(&plan),
                "plan",
                "09:00",
                "09:30",
                job.replanned,
            ),
            (
                Reviewed::Change(&plan),
                "code",
                "11:30",
                "12:30",
                job.reworked,
            ),
        ] {
            if sent_back {
                let id = format!("{}-{kind}-1", job.slug);
                h.review(&id, &of, back, "Not yet.", &["Look again."], first);
            }
            let id = format!("{}-{kind}-2", job.slug);
            h.review(&id, &of, fine, "That will do.", &[], second);
        }
    }
    status_of_all(&mut h, "needs-review", "11:00");
    status_of_all(&mut h, "done", "13:00");
    History {
        dir: h.dir,
        commits: h.commits,
    }
}

fn pre_tier(h: &mut Builder) {
    h.day("2026-05-04");
    let pipe = h.phase(
        "drip-lines",
        1,
        "Lay the main pipe",
        "Bury the main pipe along the south hedge. Leave a riser at every fourth bed.",
        None,
        "08:00",
    );
    h.status(&pipe, "in-progress", "08:30");
    h.status(&pipe, "needs-review", "11:00");
    h.status(&pipe, "done", "12:00");

    h.day("2026-05-06");
    let valve = h.phase(
        "drip-lines",
        2,
        "Fit the valve timer",
        "Fit a clockwork timer to the main valve so that the beds drink before sunrise.",
        None,
        "08:00",
    );
    h.status(&valve, "in-progress", "08:30");
    h.status(&valve, "needs-review", "10:00");
    h.status(&valve, "in-progress", "10:30");
    h.status(&valve, "needs-review", "11:30");
    h.status(&valve, "done", "12:00");

    h.day("2026-05-08");
    let label = h.task(
        "label-the-seed-beds",
        "Label the seed beds",
        "Paint a slate for each seed bed and stand it at the north end.",
        "08:00",
    );
    h.status(&label, "in-progress", "08:30");
    h.status(&label, "blocked", "09:00");
    h.status(&label, "in-progress", "14:00");
    h.status(&label, "done", "15:00");
}

fn tier(h: &mut Builder) {
    h.day("2026-07-06");
    let read = h.phase(
        "frost-alarm",
        1,
        "Read the thermometer",
        "Read the orchard thermometer every ten minutes. Keep the lowest reading of the night.",
        Some(Difficulty::Hard),
        "08:00",
    );
    h.status(&read, "in-progress", "08:30");
    let plan = "thermometer-by-the-gate";
    let text = "Hang the thermometer on the gate post and copy its reading into the night book.";
    h.plan(plan, &read, None, PlanStatus::Approved, text, "09:00");
    h.review(
        "thermometer-plan-1",
        &Reviewed::Plan(plan),
        Verdict::Approve,
        "The gate post is shaded all day, so the reading is honest.",
        &[],
        "09:30",
    );
    h.status(&read, "needs-review", "11:00");
    h.review(
        "thermometer-code-1",
        &Reviewed::Change(plan),
        Verdict::Approve,
        "The night book has a reading for every ten minutes.",
        &[],
        "11:30",
    );
    h.status(&read, "done", "12:00");

    h.day("2026-07-08");
    let ring = h.phase(
        "frost-alarm",
        2,
        "Ring the bell",
        "Ring the barn bell when the reading falls under two degrees.",
        Some(Difficulty::Moderate),
        "08:00",
    );
    h.status(&ring, "in-progress", "08:30");
    let first = "bell-on-a-long-rope";
    let text = "Run a rope from the gate post to the bell and let a weight pull it.";
    h.plan(first, &ring, None, PlanStatus::Draft, text, "09:00");
    h.review(
        "bell-plan-1",
        &Reviewed::Plan(first),
        Verdict::RequestChanges,
        "The rope crosses the cart track.",
        &["A loaded cart would snag the rope and ring the bell at noon."],
        "09:20",
    );
    h.plan(first, &ring, None, PlanStatus::Superseded, text, "09:40");
    let second = "bell-with-a-spring-hammer";
    let text = "Mount a spring hammer beside the bell and trip it from the thermometer's float.";
    h.plan(
        second,
        &ring,
        Some(first),
        PlanStatus::Approved,
        text,
        "10:00",
    );
    h.review(
        "bell-plan-2",
        &Reviewed::Plan(second),
        Verdict::Approve,
        "Nothing crosses the cart track now.",
        &[],
        "10:30",
    );
    h.status(&ring, "needs-review", "12:00");
    h.review(
        "bell-code-1",
        &Reviewed::Change(second),
        Verdict::Approve,
        "The hammer struck on the first cold night.",
        &[],
        "12:30",
    );
    h.status(&ring, "done", "13:00");

    h.day("2026-07-10");
    let silence = h.phase(
        "frost-alarm",
        3,
        "Silence the bell",
        "Let whoever wakes first silence the bell with one pull of the cord.",
        Some(Difficulty::Easy),
        "08:00",
    );
    h.status(&silence, "in-progress", "08:30");
    let plan = "cord-by-the-kitchen-door";
    let text = "Hang a cord by the kitchen door that lifts the hammer off its catch.";
    h.plan(plan, &silence, None, PlanStatus::Approved, text, "09:00");
    h.review(
        "cord-plan-1",
        &Reviewed::Plan(plan),
        Verdict::Approve,
        "The cord can be reached in slippers.",
        &[],
        "09:30",
    );
    h.status(&silence, "needs-review", "11:00");
    h.review(
        "cord-code-1",
        &Reviewed::Change(plan),
        Verdict::RequestChanges,
        "One pull is not always enough.",
        &[
            "The catch slips back when the cord is let go quickly.",
            "A short person cannot reach the cord.",
        ],
        "11:30",
    );
    h.status(&silence, "in-progress", "11:40");
    h.status(&silence, "needs-review", "13:00");
    h.status(&silence, "done", "14:00");

    h.day("2026-07-13");
    let oil = h.task(
        "oil-the-gate",
        "Oil the gate",
        "Oil both hinges of the orchard gate, and the latch if it sticks.",
        "08:00",
    );
    h.status(&oil, "in-progress", "08:30");
    h.status(&oil, "blocked", "09:00");
    h.status(&oil, "in-progress", "15:00");
    h.status(&oil, "done", "15:30");
}

fn effort(h: &mut Builder) {
    // Three rounds of planning, and a fourth after the implementer was
    // launched at 11:05. Nothing written after that may be in the record.
    h.day("2026-10-05");
    let weigh = h.phase(
        "harvest-ledger",
        1,
        "Weigh the crates",
        "Weigh each crate as it leaves the row and write the weight in the ledger.",
        Some(Difficulty::Moderate),
        "08:00",
    );
    h.status(&weigh, "in-progress", "08:30");
    let plan = "scales-at-the-row-end";
    let mut plan_text = |text: &str, status: PlanStatus, at: &str| {
        h.plan(plan, &weigh, None, status, text, at);
    };
    plan_text(
        "Carry every crate to the barn scales.",
        PlanStatus::Draft,
        "09:00",
    );
    plan_text(
        "Set the barn scales on a barrow and push it along the rows.",
        PlanStatus::Draft,
        "10:00",
    );
    plan_text(
        "Stand a small scale at each row end and weigh the crates there.",
        PlanStatus::Approved,
        "10:40",
    );
    plan_text(
        "Stand a small scale at each row end, on a flat stone.",
        PlanStatus::ChangesRequested,
        "12:00",
    );
    h.review(
        "scales-plan-1",
        &Reviewed::Plan(plan),
        Verdict::RequestChanges,
        "The barn is too far from the lower rows.",
        &[
            "Forty crates a day would each cross the whole orchard.",
            "Nobody is named to read the scales.",
        ],
        "09:30",
    );
    h.review(
        "scales-plan-2",
        &Reviewed::Plan(plan),
        Verdict::RequestChanges,
        "The barrow helps, but the scales will not survive it.",
        &["Barn scales lose their balance on rough grass."],
        "10:20",
    );
    h.review(
        "scales-plan-3",
        &Reviewed::Plan(plan),
        Verdict::Approve,
        "Small scales at the row ends will do.",
        &[],
        "11:00",
    );
    h.review(
        "scales-plan-4",
        &Reviewed::Plan(plan),
        Verdict::RequestChanges,
        "The flat stones came up only once the scales were standing.",
        &["Say how a stone is levelled."],
        "12:30",
    );
    h.rewrite(
        &weigh,
        "Weigh each crate at the row end, on a scale that stands level.",
        "13:00",
    );
    h.status(&weigh, "needs-review", "13:10");
    h.review(
        "scales-code-1",
        &Reviewed::Change(plan),
        Verdict::Approve,
        "Every crate of the first row has its weight.",
        &[],
        "13:30",
    );
    h.status(&weigh, "done", "14:00");

    h.day("2026-10-07");
    let price = h.phase(
        "harvest-ledger",
        2,
        "Price the pears",
        "Look up the market price of each kind of pear and enter it beside the weight.",
        Some(Difficulty::Easy),
        "08:00",
    );
    h.status(&price, "in-progress", "08:30");
    let plan = "price-list-from-the-market";
    let text = "Copy the price board on market day and enter each price by kind.";
    h.plan(plan, &price, None, PlanStatus::Approved, text, "09:00");
    h.review(
        "prices-plan-1",
        &Reviewed::Plan(plan),
        Verdict::Approve,
        "The board names every kind we grow.",
        &[],
        "09:40",
    );
    h.status(&price, "needs-review", "14:00");
    h.review(
        "prices-code-1",
        &Reviewed::Change(plan),
        Verdict::RequestChanges,
        "Two kinds of pear share one price.",
        &["The winter pears are entered at the summer price."],
        "14:30",
    );
    h.status(&price, "in-progress", "14:40");
    h.status(&price, "needs-review", "15:30");
    h.review(
        "prices-code-2",
        &Reviewed::Change(plan),
        Verdict::Approve,
        "Each kind has a price of its own.",
        &[],
        "16:00",
    );
    h.status(&price, "done", "17:30");

    h.day("2026-10-09");
    let print = h.phase(
        "harvest-ledger",
        3,
        "Print the labels",
        "Print a label for each crate with its weight, its kind and the day it was picked.",
        Some(Difficulty::Hard),
        "08:00",
    );
    h.status(&print, "in-progress", "08:30");
    let plan = "labels-from-a-stamp";
    let text = "Cut a stamp for each kind of pear and write the weight and the day by hand.";
    h.plan(plan, &print, None, PlanStatus::Approved, text, "08:50");
    h.review(
        "labels-plan-1",
        &Reviewed::Plan(plan),
        Verdict::Approve,
        "A stamp for each kind is cheap to cut.",
        &[],
        "09:20",
    );
    h.status(&print, "needs-review", "12:00");
    h.review(
        "labels-code-1",
        &Reviewed::Change(plan),
        Verdict::Approve,
        "The labels stay on in the rain.",
        &[],
        "12:30",
    );
    h.status(&print, "done", "13:30");

    h.day("2026-10-12");
    let count = h.phase(
        "harvest-ledger",
        4,
        "Count the ladders",
        "Count the ladders in the shed each evening and note which one is missing.",
        Some(Difficulty::Moderate),
        "08:00",
    );
    h.status(&count, "in-progress", "08:30");
    let plan = "ladder-tally-on-the-shed-door";
    let text = "Chalk a tally on the shed door every evening.";
    let status = PlanStatus::ChangesRequested;
    h.plan(plan, &count, None, status, text, "09:00");
    h.review(
        "ladders-plan-1",
        &Reviewed::Plan(plan),
        Verdict::RequestChanges,
        "A tally does not say which ladder is gone.",
        &["Number the ladders before counting them."],
        "09:30",
    );
    h.status(&count, "blocked", "10:00");
    h.status(&count, "in-progress", "15:00");
    h.status(&count, "done", "16:00");

    // Approved at 09:10, implemented from 09:15 and committed only at 09:40.
    h.day("2026-10-14");
    let book = h.phase(
        "harvest-ledger",
        5,
        "Book the cart",
        "Book the cart for market day and write its number in the ledger.",
        Some(Difficulty::Easy),
        "08:00",
    );
    h.status(&book, "in-progress", "08:30");
    let plan = "cart-from-the-mill";
    let text = "Ask the miller for the long cart and pay him in cider.";
    h.review(
        "cart-plan-1",
        &Reviewed::Plan(plan),
        Verdict::Approve,
        "The miller has lent it before.",
        &[],
        "09:10",
    );
    h.plan(plan, &book, None, PlanStatus::Approved, text, "09:40");
    h.status(&book, "needs-review", "10:30");
    h.review(
        "cart-code-1",
        &Reviewed::Change(plan),
        Verdict::Approve,
        "The cart is booked and its number is in the ledger.",
        &[],
        "11:00",
    );
    h.status(&book, "done", "12:00");

    h.day("2026-10-16");
    let mend = h.task(
        "mend-the-scarecrow",
        "Mend the scarecrow",
        "Sew the scarecrow's left arm back on and give it a new hat.",
        "08:00",
    );
    h.status(&mend, "in-progress", "08:30");
    h.review(
        "scarecrow-1",
        &Reviewed::Item(&mend),
        Verdict::Approve,
        "The arm holds and the crows keep away.",
        &[],
        "10:00",
    );
    h.status(&mend, "done", "11:00");

    h.day("2026-10-18");
    let sweep = h.task(
        "sweep-the-barn",
        "Sweep the barn",
        "Sweep the barn floor before the crates come in.",
        "08:00",
    );
    h.status(&sweep, "in-progress", "08:30");
    h.status(&sweep, "done", "09:30");
}

/// The items that are in no corpus: one for each reason, the first two named
/// by `exclusions.json`, and one that is not finished.
fn left_out(h: &mut Builder) {
    for (day, slug, title, body, statuses) in [
        (
            "2026-10-20",
            "paint-the-fence",
            "Paint the fence",
            "Paint the west fence green.",
            &["in-progress", "done"][..],
        ),
        (
            "2026-10-21",
            "trim-the-shared-hedge",
            "Trim the shared hedge",
            "Trim our side of the hedge, as the neighbour's garden book asks.",
            &["in-progress", "done"],
        ),
        (
            "2026-10-22",
            "dig-a-carp-pond",
            "Dig a carp pond",
            "Dig a pond behind the barn and stock it with carp.",
            &["in-progress", "wont-fix"],
        ),
        // Started and finished in one commit.
        (
            "2026-10-23",
            "rake-the-plum-leaves",
            "Rake the plum leaves",
            "Rake the leaves from under the plum trees.",
            &["done"],
        ),
    ] {
        h.day(day);
        let task = h.task(slug, title, body, "08:00");
        for (status, at) in statuses.iter().zip(["09:00", "10:00"]) {
            h.status(&task, status, at);
        }
    }

    // Already started in its first commit.
    h.day("2026-10-24");
    let figs = h.write_task(
        "wrap-the-fig-tree",
        "Wrap the fig tree",
        "Wrap the fig tree in straw before the first frost.",
        TaskStatus::InProgress,
    );
    h.commit("08:00");
    h.status(&figs, "done", "09:00");

    h.day("2026-10-26");
    let seal = h.phase(
        "harvest-ledger",
        6,
        "Seal the cider",
        "Seal the cider barrels with wax and date each one.",
        Some(Difficulty::Easy),
        "08:00",
    );
    h.status(&seal, "in-progress", "08:30");
}

/// The run records: one of the `harvest-ledger` roadmap, and one of a task.
fn runs(h: &mut Builder) {
    let unit = |unit: &str, attempt: u32, started: &str, ended: &str, outcome: &str| RunUnit {
        unit: unit.to_owned(),
        attempt,
        started: time(started),
        ended: Some(time(ended)),
        outcome: Some(outcome.to_owned()),
        rounds: Vec::new(),
    };
    let round = |step: &str, model: &str, effort: Effort| RunRound {
        step: step.to_owned(),
        model: model.to_owned(),
        effort,
        round: 0,
        provider: None,
    };
    let mut weigh = unit(
        "phase-1-weigh-the-crates",
        1,
        "2026-10-05T08:20:00Z",
        "2026-10-05T13:50:00Z",
        "reviewed",
    );
    weigh.rounds = vec![
        round("plan", "opus", Effort::High),
        round("implement", "sonnet", Effort::Medium),
    ];
    h.run(
        "harvest-ledger-run",
        RunTarget::Roadmap("harvest-ledger".to_owned()),
        vec![
            weigh,
            unit(
                "phase-2-price-the-pears",
                1,
                "2026-10-07T08:20:00Z",
                "2026-10-07T12:00:00Z",
                "escalated",
            ),
            unit(
                "phase-2-price-the-pears",
                2,
                "2026-10-07T13:00:00Z",
                "2026-10-07T17:00:00Z",
                "reviewed",
            ),
            unit(
                "phase-3-print-the-labels",
                1,
                "2026-10-09T08:20:00Z",
                "2026-10-09T10:00:00Z",
                "rework",
            ),
            unit(
                "phase-3-print-the-labels",
                2,
                "2026-10-09T10:30:00Z",
                "2026-10-09T13:00:00Z",
                "reviewed",
            ),
            unit(
                "phase-4-count-the-ladders",
                1,
                "2026-10-12T08:20:00Z",
                "2026-10-12T09:50:00Z",
                "rework",
            ),
            unit(
                "phase-5-book-the-cart",
                1,
                "2026-10-14T08:20:00Z",
                "2026-10-14T11:30:00Z",
                "reviewed",
            ),
            unit(
                "phase-6-seal-the-cider",
                1,
                "2026-10-26T08:20:00Z",
                "2026-10-26T11:00:00Z",
                "rework",
            ),
        ],
    );
    h.run(
        "mend-the-scarecrow-run",
        RunTarget::Task("mend-the-scarecrow".to_owned()),
        vec![unit(
            "mend-the-scarecrow",
            1,
            "2026-10-16T08:20:00Z",
            "2026-10-16T10:30:00Z",
            "reviewed",
        )],
    );
}

/// What a review is of.
enum Reviewed<'a> {
    /// The plan of that slug.
    Plan(&'a str),
    /// The change made from the plan of that slug.
    Change(&'a str),
    /// The document of an item.
    Item(&'a ItemRef),
}

fn plan_ref(slug: &str) -> ItemRef {
    ItemRef::Plan {
        slug: slug.to_owned(),
    }
}

fn time(at: &str) -> Timestamp {
    at.parse().expect("an RFC 3339 time")
}

fn document<T>(frontmatter: T, body: &str) -> Document<T> {
    Document {
        frontmatter,
        body: format!("{body}\n"),
        unknown: UnknownKeys::default(),
    }
}

/// Writes documents through each kind's typed writer and commits them at the
/// times it is told, `HH:MM` in UTC on the current day.
struct Builder {
    dir: TempDir,
    store: GitStore,
    day: String,
    commits: Vec<String>,
}

impl Builder {
    /// A plan repo with the project and its roadmaps.
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = GitStore::init(dir.path()).expect("git init");
        rdm_core::ops::init::init(&mut store).expect("rdm init");
        rdm_core::ops::project::create_project(&mut store, PROJECT, "Sample orchard")
            .expect("project");
        for (slug, title, phases) in ROADMAPS {
            let roadmap = Roadmap {
                project: PROJECT.to_owned(),
                roadmap: slug.to_owned(),
                title: title.to_owned(),
                phases: phases.iter().map(ToString::to_string).collect(),
                dependencies: None,
                priority: None,
                tags: None,
            };
            rdm_ext_roadmaps::io::write_roadmap(&mut store, PROJECT, slug, &document(roadmap, ""))
                .expect("roadmap");
        }
        let mut h = Self {
            dir,
            store,
            day: "2026-05-01".to_owned(),
            commits: Vec::new(),
        };
        h.commit("08:00");
        h
    }

    /// Makes `day` the current day.
    fn day(&mut self, day: &str) {
        day.clone_into(&mut self.day);
    }

    fn at(&self, clock: &str) -> Timestamp {
        time(&format!("{}T{clock}:00Z", self.day))
    }

    fn date(&self) -> jiff::civil::Date {
        self.day.parse().expect("a date")
    }

    /// Commits everything written so far.
    fn commit(&mut self, clock: &str) {
        let root = self.dir.path();
        Store::commit(&mut self.store).expect("flush");
        git(root, &["add", "-A"]);
        let at = self.at(clock).to_string();
        let out = git_command()
            .args(["commit", "-q", "-m", "Tend the orchard"])
            .env("GIT_AUTHOR_DATE", &at)
            .env("GIT_COMMITTER_DATE", &at)
            .current_dir(root)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "{out:?}");
        let head = git(root, &["rev-parse", "HEAD"]).stdout;
        let head = String::from_utf8(head).expect("utf-8");
        self.commits.push(head.trim().to_owned());
    }

    /// Commits a new phase, whose stem is its number and its title.
    fn phase(
        &mut self,
        roadmap: &str,
        number: u32,
        title: &str,
        body: &str,
        difficulty: Option<Difficulty>,
        clock: &str,
    ) -> ItemRef {
        let slug = title.to_lowercase().replace(' ', "-");
        let stem = format!("phase-{number}-{slug}");
        let phase = Phase {
            phase: number,
            title: title.to_owned(),
            status: PhaseStatus::NotStarted,
            tags: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            difficulty,
            model: None,
            blocked_reason: None,
            gate_override: None,
        };
        let doc = document(phase, body);
        rdm_ext_roadmaps::io::write_phase(&mut self.store, PROJECT, roadmap, &stem, &doc)
            .expect("phase");
        self.commit(clock);
        ItemRef::Phase {
            roadmap: roadmap.to_owned(),
            stem,
        }
    }

    /// Commits a new open task.
    fn task(&mut self, slug: &str, title: &str, body: &str, clock: &str) -> ItemRef {
        let item = self.write_task(slug, title, body, TaskStatus::Open);
        self.commit(clock);
        item
    }

    fn write_task(&mut self, slug: &str, title: &str, body: &str, status: TaskStatus) -> ItemRef {
        let task = Task {
            project: PROJECT.to_owned(),
            title: title.to_owned(),
            status,
            priority: Priority::Medium,
            created: self.date(),
            tags: None,
            fingerprints: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        };
        rdm_ext_tasks::io::write_task(&mut self.store, PROJECT, slug, &document(task, body))
            .expect("task");
        ItemRef::Task {
            slug: slug.to_owned(),
        }
    }

    /// Commits `item` in `status`.
    fn status(&mut self, item: &ItemRef, status: &str, clock: &str) {
        let today = self.date();
        self.edit(item, Some((status, today)), None);
        self.commit(clock);
    }

    /// Commits `item` with another body.
    fn rewrite(&mut self, item: &ItemRef, body: &str, clock: &str) {
        self.edit(item, None, Some(body));
        self.commit(clock);
    }

    fn edit(
        &mut self,
        item: &ItemRef,
        status: Option<(&str, jiff::civil::Date)>,
        body: Option<&str>,
    ) {
        let store = &mut self.store;
        match item {
            ItemRef::Phase { roadmap, stem } => {
                let mut doc =
                    rdm_ext_roadmaps::io::load_phase(store, PROJECT, roadmap, stem).expect("phase");
                if let Some((status, today)) = status {
                    let status: PhaseStatus = status.parse().expect("a phase status");
                    doc.frontmatter.status = status;
                    doc.frontmatter.completed = status.is_terminal().then_some(today);
                }
                if let Some(body) = body {
                    doc.body = format!("{body}\n");
                }
                rdm_ext_roadmaps::io::write_phase(store, PROJECT, roadmap, stem, &doc)
                    .expect("phase");
            }
            ItemRef::Task { slug } => {
                let mut doc = rdm_ext_tasks::io::load_task(store, PROJECT, slug).expect("task");
                if let Some((status, today)) = status {
                    let status: TaskStatus = status.parse().expect("a task status");
                    doc.frontmatter.status = status;
                    doc.frontmatter.completed = status.is_terminal().then_some(today);
                }
                if let Some(body) = body {
                    doc.body = format!("{body}\n");
                }
                rdm_ext_tasks::io::write_task(store, PROJECT, slug, &doc).expect("task");
            }
            other => panic!("{other:?} is no phase or task"),
        }
    }

    /// Commits plan `slug` of `item` as given, new or again.
    fn plan(
        &mut self,
        slug: &str,
        item: &ItemRef,
        supersedes: Option<&str>,
        status: PlanStatus,
        body: &str,
        clock: &str,
    ) {
        self.write_plan(slug, item, supersedes, status, body);
        self.commit(clock);
    }

    fn write_plan(
        &mut self,
        slug: &str,
        item: &ItemRef,
        supersedes: Option<&str>,
        status: PlanStatus,
        body: &str,
    ) {
        let plan = Plan {
            project: PROJECT.to_owned(),
            plan: slug.to_owned(),
            title: slug.replace('-', " "),
            implements: item.clone(),
            supersedes: supersedes.map(plan_ref),
            status,
            created: self.date(),
            updated: self.date(),
        };
        rdm_ext_plans::io::write_plan(&mut self.store, PROJECT, slug, &document(plan, body))
            .expect("plan");
    }

    /// Writes a review submitted at `clock`. It lands with the next commit:
    /// the miner reads reviews as they are now. Each comment has since been
    /// answered.
    fn review(
        &mut self,
        id: &str,
        of: &Reviewed<'_>,
        verdict: Verdict,
        summary: &str,
        comments: &[&str],
        clock: &str,
    ) {
        let (target, implements) = match of {
            Reviewed::Plan(slug) => (ReviewTarget::from(plan_ref(slug)), None),
            Reviewed::Change(slug) => {
                let change = ReviewTarget::Change {
                    head: "a".repeat(40),
                    base: None,
                };
                (change, Some(plan_ref(slug)))
            }
            Reviewed::Item(item) => (ReviewTarget::from((*item).clone()), None),
        };
        let comments = comments.iter().zip(1..).map(|(body, id): (_, u32)| {
            let comment = serde_json::json!({
                "id": id, "status": "addressed", "body": body, "reply": "Seen to since.",
            });
            serde_json::from_value(comment).expect("comment")
        });
        let review = Review {
            id: id.to_owned(),
            author: "head-gardener".to_owned(),
            target,
            state: ReviewState::Addressed,
            verdict: Some(verdict),
            created: self.at(clock),
            submitted: Some(self.at(clock)),
            created_commit: None,
            implements,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
            comments: comments.collect(),
        };
        rdm_ext_reviews::io::write_review(&mut self.store, PROJECT, id, &document(review, summary))
            .expect("review");
    }

    fn run(&mut self, id: &str, target: RunTarget, units: Vec<RunUnit>) {
        let run = Run {
            id: id.to_owned(),
            project: PROJECT.to_owned(),
            driver: RunDriver::DispatchPhase,
            target,
            session_uuid: Some(format!("{id}-session")),
            session_uuids: vec![],
            args: None,
            status: RunStatus::Closed,
            started: units[0].started,
            ended: units.last().and_then(|u| u.ended),
            stop_reason: Some("done".to_owned()),
            units,
        };
        rdm_ext_runs::ops::write_run(&mut self.store, PROJECT, id, &document(run, ""))
            .expect("run");
    }
}
