//! Requests that meet at one shared executable's process: they take turns, a
//! wait is refused at the deadline of the call that waits, and two requests
//! that would wait for each other never do. What a request waited is not the
//! child's time — but it is a page's, so a slot is filled by a deadline the
//! wait does not move.
//!
//! A child is kept busy at the built-in `gate`, which its operation calls
//! through the host and which lets it go on when the test says so.

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Barrier, Condvar, LazyLock, Mutex, mpsc};
use std::time::Duration;

use rdm_devtools::ext_fixture::{NestedCall, Scenario, ScenarioExtension, SlotDoes, SlotScenario};
use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    AdapterHints, Error, ErrorClass, EventDetail, EventName, ExecutableExtension, Extension,
    ExtensionError, ExtensionHost, ExtensionHostBuilder, FailureKind, Fragment, FragmentContent,
    FragmentFailure, Host, HttpMounts, Manifest, ManifestCache, OperationSpec, Ports,
    SharedExecutable, SlotQuery, SlotSpec, SubscriberFailure,
};
use rdm_kernel::KindRegistry;
use serde_json::{Value, json};

use support::ext::{
    CountingStore, context, fixture_copy, kinds, log_lines, scenario, starts, store, widgets,
};

static KINDS: LazyLock<KindRegistry> = LazyLock::new(kinds);

/// How long anything may take that must end.
const WATCHDOG: Duration = Duration::from_secs(30);

/// How long a request that must wait is watched before it is believed to.
const STILL_WAITING: Duration = Duration::from_millis(200);

/// Where calls of [`Gate`] stop, and how the test lets them go on.
#[derive(Default)]
struct Latch {
    /// How many calls came, and whether they may go on.
    state: Mutex<(usize, bool)>,
    changed: Condvar,
}

impl Latch {
    fn until(&self, what: &str, done: impl Fn(&(usize, bool)) -> bool) {
        let state = self.state.lock().unwrap();
        let (_state, waited) = self
            .changed
            .wait_timeout_while(state, WATCHDOG, |state| !done(state))
            .unwrap();
        assert!(!waited.timed_out(), "{what}");
    }

    fn come(&self) {
        self.state.lock().unwrap().0 += 1;
        self.changed.notify_all();
    }

    fn open(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }

    /// Waits until a call stops here.
    fn parked(&self) {
        self.until("no call came to the gate", |state| state.0 > 0);
    }
}

/// The built-in `gate`: `gate.enter` stops until the latch is open, and
/// `gate.meet` until two calls have come to it. It fills the slot `nav` with
/// nothing, but the latch counts that it was asked.
struct Gate(Arc<Latch>);

impl Extension for Gate {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let op = |name: &str| OperationSpec {
            name: name.to_string(),
            summary: name.to_string(),
            input: json!({}),
            output: json!({}),
            mutates: false,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        };
        Ok(Manifest {
            name: "gate".to_string(),
            version: Version::new(1, 0, 0),
            api: VersionReq::parse("^0.1").unwrap(),
            requires: BTreeMap::new(),
            operations: vec![op("gate.enter"), op("gate.meet"), op("gate.nav")],
            subscriptions: Vec::new(),
            routes: Vec::new(),
            assets: Vec::new(),
            slots: vec![SlotSpec::new("nav", "gate.nav")],
            fields: Vec::new(),
        })
    }

    fn call(&mut self, op: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        self.0.come();
        match op {
            "gate.meet" => self.0.until("the other never came", |state| state.0 >= 2),
            "gate.enter" => self.0.until("the gate was never opened", |state| state.1),
            _ => {}
        }
        Ok(json!({}))
    }
}

/// The shared executables of one server, the built-ins beside them, and the
/// gate they stop at.
#[derive(Clone)]
struct Server {
    shared: Vec<SharedExecutable>,
    latch: Arc<Latch>,
}

impl Server {
    /// A server of the fixture `scenarios`, each a copy below `dir`.
    fn new(dir: &Path, scenarios: &[Scenario]) -> Server {
        let shared = scenarios
            .iter()
            .map(|scenario| {
                let exe = fixture_copy(dir, &scenario.name, scenario);
                let cache = ManifestCache::new(dir.join("cache"));
                let shared = SharedExecutable::new(ExecutableExtension::new(exe).with_cache(cache));
                shared.handle().manifest().unwrap();
                shared
            })
            .collect();
        let latch = Arc::default();
        Server { shared, latch }
    }

    /// One request, on a thread of its own: a host with `adjust`ed deadlines,
    /// called once. Its answer, and how often its store was committed.
    fn request(
        &self,
        adjust: impl FnOnce(ExtensionHostBuilder<'static>) -> ExtensionHostBuilder<'static>
        + Send
        + 'static,
        op: &'static str,
        input: Value,
    ) -> Request {
        let server = self.clone();
        let (answer, answered) = mpsc::channel();
        std::thread::spawn(move || {
            let mut builder = ExtensionHost::builder(&KINDS)
                .extension(Box::new(Gate(server.latch.clone())))
                .extension(Box::new(ScenarioExtension::new(Scenario::new("other"))));
            for shared in &server.shared {
                builder = builder.extension(shared.handle());
            }
            let mut host = adjust(builder).build();
            let mut store = CountingStore::new(store());
            let result = host.call(Ports::new(&mut store, context()), op, input);
            let _ = answer.send((result.map(|outcome| outcome.output), store.commits));
        });
        Request(answered)
    }

    /// Keeps the first executable busy in a call of its own until the latch
    /// is open.
    fn hold(&self) -> Request {
        let held = self.request(|host| host, "fx.nested", json!({ "op": "gate.enter" }));
        self.latch.parked();
        held
    }
}

/// A request under way.
struct Request(mpsc::Receiver<(rdm_host::Result<Value>, usize)>);

impl Request {
    /// Its answer, which must come.
    fn answer(&self) -> (rdm_host::Result<Value>, usize) {
        self.0
            .recv_timeout(WATCHDOG)
            .expect("the request was never answered")
    }

    fn is_waiting(&self) -> bool {
        self.0.recv_timeout(STILL_WAITING).is_err()
    }
}

/// The extension error `err` carries.
fn extension_error(err: &Error) -> &ExtensionError {
    match err {
        Error::Extension { error, .. } => error,
        other => panic!("{other:?}"),
    }
}

/// The fixture `fx` below `dir`, logging its starts.
fn fx(dir: &Path) -> Scenario {
    scenario("fx", &dir.join("log"))
}

#[test]
fn many_concurrent_calls_each_get_their_own_answer() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(dir.path(), &[fx(dir.path())]);
    let together = Arc::new(Barrier::new(16));
    let requests: Vec<(String, Request)> = (0..16)
        .map(|i| {
            let together = together.clone();
            let text = format!("request {i}");
            let input = json!({ "text": text });
            let start = move |host| {
                together.wait();
                host
            };
            (text, server.request(start, "fx.echo", input))
        })
        .collect();
    for (text, request) in requests {
        assert_eq!(request.answer().0.unwrap()["text"], json!(text));
    }
    let log = dir.path().join("log");
    assert_eq!(starts(&log).len(), 1, "{:?}", log_lines(&log));
}

#[test]
fn a_waiter_past_its_deadline_is_refused_and_the_child_stays() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(dir.path(), &[fx(dir.path())]);
    let holder = server.hold();

    let deadline = Duration::from_millis(300);
    let short = move |host: ExtensionHostBuilder<'static>| host.call_deadline(deadline);
    let waiter = server.request(short, "fx.echo", json!({ "text": "hello" }));
    let refused = waiter.answer().0.unwrap_err();
    let error = extension_error(&refused);
    assert_eq!(error.code, "host.extension-busy", "{error:?}");
    assert_eq!(error.class, ErrorClass::Refused);
    assert!(error.message.contains("`fx`"), "{}", error.message);

    server.latch.open();
    assert_eq!(holder.answer().0.unwrap(), json!({ "ok": {} }));
    let log = dir.path().join("log");
    let pid = server.shared[0].pid().expect("the child is running");
    assert_eq!(starts(&log), [pid], "it is the child that was there before");
}

#[test]
fn crossed_calls_end_with_one_refused() {
    let dir = tempfile::tempdir().unwrap();
    let crossing = |name: &str, other: &str| Scenario {
        op_calls: vec![
            NestedCall {
                op: "gate.meet".to_string(),
                input: json!({}),
            },
            NestedCall {
                op: format!("{other}.note"),
                input: json!({ "id": "x", "text": "hello" }),
            },
        ],
        ..scenario(name, &dir.path().join(format!("{name}.log")))
    };
    let server = Server::new(dir.path(), &[crossing("fa", "fb"), crossing("fb", "fa")]);

    // Each is in the middle of a call to its own extension when it calls the
    // other's.
    let echo = json!({ "text": "hello" });
    let requests = ["fa.echo", "fb.echo"].map(|op| server.request(|host| host, op, echo.clone()));
    let answers = requests.map(|request| request.answer().0);

    let refused: Vec<&Error> = answers.iter().filter_map(|it| it.as_ref().err()).collect();
    assert_eq!(refused.len(), 1, "exactly one is refused: {answers:?}");
    let error = extension_error(refused[0]);
    assert_eq!(error.class, ErrorClass::Refused, "{error:?}");
    assert!(
        error.message.contains("neither could go on"),
        "{}",
        error.message
    );
    for name in ["fa", "fb"] {
        let op = if name == "fa" { "fa.note" } else { "fb.note" };
        let still = server.request(|host| host, op, json!({ "id": "y", "text": "still" }));
        assert_eq!(still.answer().0.unwrap()["text"], "still");
        let log = dir.path().join(format!("{name}.log"));
        assert_eq!(starts(&log).len(), 1, "{:?}", log_lines(&log));
    }
}

/// The one test that takes its time: the waits must outlast each other. The
/// child is held for six seconds of the caller's ten, and then works for six.
#[test]
fn time_spent_waiting_is_not_the_childs() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(dir.path(), &[fx(dir.path())]);
    let holder = server.hold();
    let ten = |host: ExtensionHostBuilder<'static>| host.call_deadline(Duration::from_secs(10));
    let waiter = server.request(ten, "fx.wait", json!({ "ms": 6000 }));
    std::thread::sleep(Duration::from_secs(6));
    server.latch.open();

    assert!(holder.answer().0.is_ok());
    let (answer, _) = waiter.answer();
    assert!(answer.is_ok(), "{answer:?}");
    let log = dir.path().join("log");
    let pid = server.shared[0].pid().expect("the child is running");
    assert_eq!(starts(&log), [pid]);
}

#[test]
fn a_child_killed_at_its_deadline_is_restarted_for_a_waiter() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(dir.path(), &[fx(dir.path())]);
    let short =
        |host: ExtensionHostBuilder<'static>| host.call_deadline(Duration::from_millis(300));
    let input = json!({ "op": "gate.enter", "then_ms": 20000 });
    let slow = server.request(short, "fx.nested", input);
    server.latch.parked();
    let waiter = server.request(|host| host, "fx.echo", json!({ "text": "next" }));
    assert!(waiter.is_waiting(), "the child is busy");
    server.latch.open();

    let killed = slow.answer().0.unwrap_err();
    assert!(
        matches!(&killed, Error::DeadlineExceeded { op, .. } if op == "fx.nested"),
        "{killed:?}"
    );
    assert_eq!(waiter.answer().0.unwrap()["text"], "next");
    let log = dir.path().join("log");
    assert_eq!(starts(&log).len(), 2, "{:?}", log_lines(&log));
}

#[test]
fn a_busy_subscriber_refuses_the_write() {
    let dir = tempfile::tempdir().unwrap();
    let guard = Scenario {
        subscriptions: vec![widgets(EventName::Validate, EventDetail::Refs)],
        ..fx(dir.path())
    };
    let server = Server::new(dir.path(), &[guard]);
    let holder = server.hold();

    let short =
        |host: ExtensionHostBuilder<'static>| host.event_deadline(Duration::from_millis(300));
    let put = json!({ "action": "put", "id": "n", "title": "New" });
    let writer = server.request(short, "other.write", put.clone());
    let (answer, commits) = writer.answer();
    let refused = answer.unwrap_err();
    let Error::Refused { failures, .. } = &refused else {
        panic!("{refused:?}");
    };
    assert_eq!(failures.len(), 1);
    assert!(
        matches!(&failures[0].failure, SubscriberFailure::Failed(error)
            if error.code == "host.extension-busy"),
        "{failures:?}"
    );
    assert_eq!(commits, 0, "nothing was written");

    // Once it is free it is asked, and the write lands.
    server.latch.open();
    assert!(holder.answer().0.is_ok());
    let (answer, commits) = server.request(|host| host, "other.write", put).answer();
    assert!(answer.is_ok(), "{answer:?}");
    assert_eq!(commits, 1);
}

/// Asks a server whose one executable, `fx`, is held by another request what
/// goes in the slot `nav`, giving each fragment `deadline`. Returns the
/// request that holds `fx` and the page's, once the page has asked `gate`,
/// the extension before `fx`.
fn nav_while_held(server: &Server, deadline: Duration) -> (Request, Request) {
    let holder = server.hold();
    let page = server.request(
        move |host| {
            let mounts = HttpMounts::new("/x", "/projects/{project}/docs/{kind}/{id}");
            host.http(mounts)
                .fragment_deadline(deadline)
                .fragment_budget(2 * deadline)
        },
        "other.fragments",
        json!(SlotQuery::new("nav")),
    );
    let asked = |state: &(usize, bool)| state.0 >= 2;
    server.latch.until("the page asked nobody", asked);
    (holder, page)
}

/// What `fx` put in the slot `page` asked for.
fn filled(page: &Request) -> FragmentContent {
    let mut found: Vec<Fragment> = serde_json::from_value(page.answer().0.unwrap()).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0).content
}

/// The fixture `fx` below `dir`, which fills the slot `nav`.
fn fx_nav(dir: &Path, does: SlotDoes) -> Scenario {
    Scenario {
        slots: vec![SlotScenario::new("nav", does)],
        ..fx(dir)
    }
}

#[test]
fn a_page_does_not_wait_out_a_busy_extension() {
    let dir = tempfile::tempdir().unwrap();
    let nav = fx_nav(dir.path(), SlotDoes::Html("nav".to_string()));
    let server = Server::new(dir.path(), &[nav]);
    let (holder, page) = nav_while_held(&server, Duration::from_secs(6));
    // `fx` is held until the page has its answer.
    let FragmentContent::Failed(FragmentFailure { kind, message }) = filled(&page) else {
        panic!("it was filled");
    };
    assert_eq!(kind, FailureKind::Busy, "{message}");
    // It waited for half its time, so that a child whose turn comes has the
    // other half.
    let waited = message.split(" ms this call").next().unwrap();
    let waited: u64 = waited.rsplit(' ').next().unwrap().parse().unwrap();
    assert!((3000..6000).contains(&waited), "{message}");

    server.latch.open();
    assert!(holder.answer().0.is_ok(), "the holder was not disturbed");
    let log = dir.path().join("log");
    let pid = server.shared[0].pid().expect("the child is running");
    assert_eq!(starts(&log), [pid], "it is the child that was there before");
}

/// Whether, of the ten seconds `fx` has to fill a slot, the one it waited for
/// its turn is gone. Not every try can tell: on a busy machine the page may
/// only come to ask for `fx` when it is free again.
fn a_wait_is_taken_from_the_time_left() -> bool {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(dir.path(), &[fx_nav(dir.path(), SlotDoes::TimeLeft)]);
    let (holder, page) = nav_while_held(&server, Duration::from_secs(10));
    std::thread::sleep(Duration::from_secs(1));
    server.latch.open();
    assert!(holder.answer().0.is_ok());
    let FragmentContent::Html(html) = filled(&page) else {
        panic!("it was not filled");
    };
    let left = html.trim_start_matches("<p>").trim_end_matches("</p>");
    left.parse::<u64>().unwrap() <= 9500
}

#[test]
fn a_page_s_wait_for_a_turn_is_not_given_back_to_the_child() {
    assert!((0..3).any(|_| a_wait_is_taken_from_the_time_left()));
}
