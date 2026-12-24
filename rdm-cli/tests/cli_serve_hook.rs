//! `rdm serve` with an authorization hook: what the hook is asked, that its
//! answer decides, that no usable answer refuses a request before anything is
//! written, and that nothing it is sent is ever shown.
//!
//! Every test runs a real `rdm serve` in its own sandbox ([`Fixture`]) and a
//! fake hook on a port of its own ([`Hook`]). How an answer is read is tested
//! in `rdm-server/src/hook.rs`, and how the settings are read beside
//! `rdm serve`.

#[path = "support/ext_fixture.rs"]
mod ext_fixture;
#[path = "support/hook.rs"]
mod hook;
#[path = "common/sandbox.rs"]
mod sandbox;
#[path = "support/serve.rs"]
mod serve;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rdm_devtools::ext_fixture::Scenario;
use serde_json::{Value, json};

use ext_fixture::{Fixture, path_str, trusted_routes, write_scenario};
use hook::{Answer, Asked, Hook, allow, ok, response};
use serve::{Response, Served};

const TASK: &str = "/projects/p/tasks/t";
const HTML: &str = "text/html";
const JSON: &str = "application/json";
/// What a refusal says when the hook answered no, and when it answered
/// nothing that can be used.
const REFUSED: &str = "The authorization hook did not allow this request.";
const FAILED: &str = "The authorization hook gave no answer this server can use";
/// How the log line of a failed hook begins.
const WARNING: &str = "WARN: the authorization hook gave no usable answer: ";

/// The flags of a server that asks the hook at `url`, and sends it
/// `Authorization` and `X-Key`.
fn asking(url: &str) -> [&str; 4] {
    [
        "--access-hook",
        url,
        "--access-hook-headers",
        "Authorization, X-Key",
    ]
}

/// `method path` with `body`, unless that is null, for an answer in `accept`,
/// as somebody with a token who claims to be someone else.
fn send(served: &Served, (method, path): (&str, &str), accept: &str, body: &Value) -> Response {
    let headers = [
        ("Accept", accept),
        ("Content-Type", JSON),
        ("Authorization", "Bearer token"),
        ("X-Rdm-Actor", "mallory"),
        ("X-Other", "other"),
    ];
    let body = match body {
        Value::Null => String::new(),
        body => body.to_string(),
    };
    served.request(method, path, &headers, &body)
}

/// [`send`]s a write: task `t`'s one tag becomes `tag`.
fn edit(served: &Served, tag: &str) -> Response {
    send(served, ("PATCH", TASK), JSON, &json!({ "tags": [tag] }))
}

/// The bodies of `asked`, by level.
fn bodies(asked: &[Asked]) -> Vec<Value> {
    let mut bodies: Vec<Value> = asked.iter().map(|asked| asked.body.clone()).collect();
    bodies.sort_by_key(ToString::to_string);
    bodies
}

fn question(level: &str, operation: Option<&str>) -> Value {
    json!({ "level": level, "operation": operation })
}

#[cfg(unix)]
#[test]
fn the_hook_is_asked_about_each_request() {
    let fx = Fixture::new();
    trusted_routes(&fx);
    let hook = Hook::start(|_| allow("ed@example.com"));
    let url = hook.url();
    let args = [&asking(&url)[..], &["--allow-sync"]].concat();
    let served = Served::start(&fx, &args);
    served.logged(&[&format!(
        "rdm serve: access from the authorization hook at http://{}, which is sent \
         `Authorization`, `X-Key`",
        hook.addr
    )]);
    let none = Value::Null;
    let new = json!({ "slug": "new", "title": "New" });
    let show = json!({ "project": "p", "slug": "t" });
    let update = json!({ "project": "p", "slug": "t", "title": "Again" });
    for (request, accept, body, level, operation, status) in [
        (("GET", TASK), JSON, &none, "read", Some("web.task"), 200),
        (("HEAD", TASK), JSON, &none, "read", Some("web.task"), 200),
        (
            ("PATCH", TASK),
            JSON,
            &json!({ "tags": ["edited"] }),
            "write",
            Some("web.task-update"),
            200,
        ),
        (
            ("GET", "/x/fx/echo/a"),
            JSON,
            &none,
            "read",
            Some("fx.echo-page"),
            200,
        ),
        // The project has no source repository to show a tour of.
        (
            ("GET", "/x/citations/projects/p/tour"),
            JSON,
            &none,
            "read",
            Some("tour.page"),
            409,
        ),
        (
            ("POST", "/x/fx/tasks?project=p"),
            JSON,
            &new,
            "write",
            Some("fx.task-page"),
            201,
        ),
        (
            ("POST", "/ops/task.show"),
            JSON,
            &show,
            "read",
            Some("task.show"),
            200,
        ),
        (
            ("POST", "/ops/task.update"),
            JSON,
            &update,
            "write",
            Some("task.update"),
            200,
        ),
        (
            ("POST", "/ops/task%2Eshow"),
            JSON,
            &show,
            "read",
            Some("task.show"),
            200,
        ),
        (
            ("POST", "/ops/repo.status"),
            JSON,
            &json!({}),
            "read",
            Some("repo.status"),
            200,
        ),
        (
            ("POST", "/ops/repo.commit"),
            JSON,
            &json!({}),
            "commit",
            Some("repo.commit"),
            200,
        ),
        (
            ("POST", "/ops/remote.list"),
            JSON,
            &json!({}),
            "sync",
            Some("remote.list"),
            200,
        ),
        // Nothing of these is run, whoever asks.
        (
            ("POST", "/ops/repo.resolve"),
            JSON,
            &json!({}),
            "read",
            None,
            403,
        ),
        (
            ("POST", "/ops/verify.run"),
            JSON,
            &json!({}),
            "read",
            None,
            403,
        ),
        (
            ("POST", "/ops/no.such"),
            JSON,
            &json!({}),
            "read",
            None,
            404,
        ),
        (("GET", "/ops"), HTML, &none, "read", None, 200),
        (("GET", "/ops/task.update"), JSON, &none, "read", None, 200),
        (
            ("GET", "/projects/p/docs/task/t"),
            HTML,
            &none,
            "read",
            None,
            200,
        ),
        (("GET", "/x/fx/app.js"), JSON, &none, "read", None, 200),
        (("GET", "/nowhere"), HTML, &none, "read", None, 404),
        (("PUT", TASK), JSON, &json!({}), "read", None, 405),
    ] {
        let answer = send(&served, request, accept, body);
        assert_eq!(answer.status, status, "{request:?}: {}", answer.body);
        let asked = hook.asked();
        assert_eq!(bodies(&asked), [question(level, operation)], "{request:?}");
        let asked = &asked[0];
        assert_eq!(asked.request, "POST /authorize?key=swordfish");
        assert_eq!(asked.header("authorization"), ["Bearer token"]);
        assert_eq!(asked.header("content-type"), [JSON]);
        assert_eq!(asked.header("accept"), [JSON]);
        for unsent in ["x-key", "x-other", "x-rdm-actor", "cookie"] {
            assert!(asked.header(unsent).is_empty(), "{unsent}: {asked:?}");
        }
    }

    // A page asks what it may offer too.
    let page = send(&served, ("GET", TASK), HTML, &none);
    assert_eq!(page.status, 200, "{}", page.body);
    let offers = [
        question("commit", None),
        question("read", Some("web.task")),
        question("sync", None),
    ];
    let asked = hook.asked();
    assert_eq!(bodies(&asked), offers);
    assert_eq!(asked[0].level(), "read");
    for asked in asked {
        assert_eq!(asked.header("authorization"), ["Bearer token"]);
    }

    // One header each, as they came, or none, which the hook judges as well.
    let both = [("X-Key", " k  1 "), ("Authorization", "Basic YTpi")];
    assert_eq!(served.request("GET", "/ops", &both, "").status, 200);
    let asked = hook.asked().remove(0);
    assert_eq!(asked.header("x-key"), ["k  1"]);
    assert_eq!(asked.header("authorization"), ["Basic YTpi"]);
    assert_eq!(served.get("/ops", JSON).status, 200);
    assert!(hook.asked().remove(0).header("authorization").is_empty());
}

#[test]
fn an_answer_decides_each_time() {
    let fx = Fixture::new();
    let answer = Arc::new(Mutex::new(String::new()));
    let given = Arc::clone(&answer);
    let hook = Hook::start(move |_| Answer::Raw(given.lock().unwrap().clone()));
    let served = Served::start(&fx, &asking(&hook.url()));
    let says = |raw: String| *answer.lock().unwrap() = raw;
    for (round, no) in [
        ok(r#"{"allow":false}"#),
        response("401 Unauthorized", "not JSON"),
        response("403 Forbidden", ""),
    ]
    .into_iter()
    .enumerate()
    {
        says(ok(r#"{"allow":true}"#));
        let edited = edit(&served, &format!("round-{round}"));
        assert_eq!(edited.status, 200, "{}", edited.body);
        let before = fx.committed_and_not();
        says(no);
        for answer in [
            edit(&served, "refused"),
            send(&served, ("GET", TASK), HTML, &Value::Null),
            send(&served, ("GET", "/nowhere"), JSON, &Value::Null),
        ] {
            assert_eq!(answer.status, 403, "{}", answer.body);
            assert!(answer.body.contains(REFUSED), "{}", answer.body);
            assert_eq!(answer.header("x-rdm-staged"), None);
        }
        assert_eq!(fx.committed_and_not(), before, "something was written");
        says(ok(r#"{"allow":true}"#));
        let task = send(&served, ("GET", TASK), JSON, &Value::Null);
        assert_eq!(task.json()["tags"], json!([format!("round-{round}")]));
    }
    // A refusal is no failure. One that is, is logged after them all.
    says(String::new());
    assert_eq!(edit(&served, "failed").status, 403);
    assert_eq!(served.logged(&[WARNING]).len(), 1, "{}", served.stderr());
}

#[test]
fn under_autocommit_a_write_is_asked_as_commit() {
    let fx = Fixture::new();
    let hook = Hook::start(|asked| Answer::Json(json!({ "allow": asked.level() != "write" })));
    let url = hook.url();
    let args = [&asking(&url)[..], &["--autocommit"]].concat();
    let served = Served::start(&fx, &args);
    let (_, before) = fx.committed_and_not();
    let edited = edit(&served, "committed");
    assert_eq!(edited.status, 200, "{}", edited.body);
    let asked = [question("commit", Some("web.task-update"))];
    assert_eq!(bodies(&hook.asked()), asked);
    let (dirty, after) = fx.committed_and_not();
    assert_eq!(dirty, "");
    assert_ne!(after, before);
}

/// The hook allows everything, but was only asked whether the route may read.
#[cfg(unix)]
#[test]
fn a_write_the_question_did_not_name_is_refused() {
    let fx = Fixture::new();
    trusted_routes(&fx);
    let hook = Hook::start(|_| allow("ed@example.com"));
    let served = Served::start(&fx, &asking(&hook.url()));
    let before = fx.committed_and_not();
    for path in ["/x/fx/sneak", "/x/fx/sneak?swallow"] {
        let answer = send(&served, ("GET", path), JSON, &Value::Null);
        assert_eq!(answer.status, 403, "{}", answer.body);
        assert!(answer.body.contains("needs the `write` level"));
        assert_eq!(
            bodies(&hook.asked()),
            [question("read", Some("fx.sneak-page"))]
        );
    }
    assert_eq!(fx.committed_and_not(), before, "something was written");
}

/// The answer to `request` with `body`, which the hook allows only once the
/// trusted executable is another, whose manifest has neither the route nor
/// `operation`, the one the hook is asked about.
///
/// The server has read that manifest by then: it finds nothing for the same
/// request sent anew. So an answer of `operation` is one of the host the
/// question was made from.
#[cfg(unix)]
fn allowed_after_a_replacement(request: (&str, &str), body: &Value, operation: &str) -> Response {
    let fx = Fixture::new();
    trusted_routes(&fx);
    // Caches the manifest, so the server starts no process of the first
    // executable, which would go on answering.
    fx.operations();
    // Only the request with `X-Key` waits.
    let hook = Hook::start(|asked| match asked.header("x-key").is_empty() {
        true => allow("ed@example.com"),
        false => Answer::Hold,
    });
    let url = hook.url();
    let args = [&asking(&url)[..], &["--access-hook-timeout", "60"]].concat();
    let served = Served::start(&fx, &args);
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            let headers = [("Accept", JSON), ("Content-Type", JSON), ("X-Key", "hold")];
            let (method, path) = request;
            let body = match body {
                Value::Null => String::new(),
                body => body.to_string(),
            };
            served.request(method, path, &headers, &body)
        });
        hook.wait_for(1);
        assert_eq!(bodies(&hook.asked()), [question("read", Some(operation))]);

        // By renaming, as an installer does: a running executable cannot be
        // written to everywhere.
        let exe = fx.dir("bin").join("rdm-ext-fx");
        let staged = fx.install("staged", Scenario::new("fx"));
        std::fs::rename(staged, &exe).unwrap();
        write_scenario(&exe, Scenario::new("fx"));
        // The server notices when it next starts the executable, runs nothing
        // on it, and reads its manifest again for the request after that.
        let echo = json!({ "text": "a" });
        let noticed = send(&served, ("POST", "/ops/fx.echo"), JSON, &echo);
        assert_eq!(noticed.status, 500, "{}", noticed.body);
        let anew = send(&served, request, JSON, body);
        assert_eq!(anew.status, 404, "{}", anew.body);

        assert!(!waiting.is_finished());
        hook.release();
        waiting.join().unwrap()
    })
}

#[cfg(unix)]
#[test]
fn the_route_the_hook_allowed_is_the_one_that_runs() {
    let request = ("GET", "/x/fx/echo/a");
    let answer = allowed_after_a_replacement(request, &Value::Null, "fx.echo-page");
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(answer.json()["text"], "a");
}

#[cfg(unix)]
#[test]
fn the_operation_the_hook_allowed_is_the_one_that_runs() {
    let input = json!({
        "method": "GET",
        "path": "/x/fx/echo/a",
        "mount": "/x/fx",
        "params": { "text": "a" },
        "query": [],
        "media_type": JSON,
        "pages": { "fallback": "/" },
    });
    let request = ("POST", "/ops/fx.echo-page");
    let answer = allowed_after_a_replacement(request, &input, "fx.echo-page");
    assert_eq!(answer.status, 200, "{}", answer.body);
    let output = &answer.json()["output"];
    assert_eq!(output["status"], 200, "{output}");
    assert!(output.to_string().contains("/x/fx"), "{output}");
}

#[test]
fn healthz_and_forged_requests_ask_nobody() {
    let fx = Fixture::new();
    let hook = Hook::start(|_| allow("ed@example.com"));
    let served = Served::start(&fx, &asking(&hook.url()));
    assert_eq!(served.get("/healthz", JSON).status, 200);
    let evil = [("Host", "evil.example"), ("Authorization", "Bearer token")];
    assert_eq!(served.request("GET", TASK, &evil, "").status, 403);
    let form = [
        ("Content-Type", "application/x-www-form-urlencoded"),
        ("Sec-Fetch-Site", "cross-site"),
        ("Authorization", "Bearer token"),
    ];
    assert_eq!(served.request("POST", TASK, &form, "title=x").status, 403);
    // Nor is it asked about a request that does not say which token counts.
    let twice = [("Authorization", "Bearer a"), ("Authorization", "Bearer b")];
    let answer = served.request("GET", TASK, &twice, "");
    assert_eq!(answer.status, 403, "{}", answer.body);
    assert!(answer.body.contains("`Authorization`"), "{}", answer.body);
    served.logged(&["WARN: ", "`Authorization`", "more than once"]);
    assert_eq!(bodies(&hook.asked()), Vec::<Value>::new());
}

/// Waits until `served` has logged `count` failures of the hook, and requires
/// that it has logged no more.
#[track_caller]
fn logged_times(served: &Served, count: usize) {
    let asked = Instant::now();
    loop {
        let logged = served.logged(&[WARNING]).len();
        if logged >= count {
            assert_eq!(logged, count, "{}", served.stderr());
            return;
        }
        assert!(asked.elapsed() < Duration::from_secs(60), "{logged}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Requires that `served` refuses a write for want of an answer, writes
/// nothing, and says `why`.
#[track_caller]
fn refuses_a_write(fx: &Fixture, served: &Served, why: &str) {
    let before = fx.committed_and_not();
    let answer = edit(served, "refused");
    assert_eq!(answer.status, 403, "{why}: {}", answer.body);
    assert!(answer.body.contains(FAILED), "{why}: {}", answer.body);
    served.logged(&[WARNING, why]);
    assert_eq!(fx.committed_and_not(), before, "{why}");
}

#[test]
fn without_a_usable_answer_nothing_is_written() {
    let fx = Fixture::new();
    // Nothing listens on port 1, and no other test can.
    let served = Served::start(&fx, &asking("http://127.0.0.1:1/"));
    refuses_a_write(&fx, &served, "could not be reached");
    drop(served);

    let slow = Hook::start(|asked| match asked.header("x-key").is_empty() {
        true => Answer::Hold,
        false => Answer::Drip,
    });
    let url = slow.url();
    let args = [&asking(&url)[..], &["--access-hook-timeout", "1"]].concat();
    let served = Served::start(&fx, &args);
    let before = fx.committed_and_not();
    for key in [None, Some(("X-Key", "drip"))] {
        let mut headers = vec![("Content-Type", JSON)];
        headers.extend(key);
        let started = Instant::now();
        let answer = served.request("PATCH", TASK, &headers, r#"{"tags":["refused"]}"#);
        assert!(started.elapsed() >= Duration::from_secs(1), "{key:?}");
        assert_eq!(answer.status, 403, "{key:?}: {}", answer.body);
        assert!(answer.body.contains(FAILED), "{key:?}: {}", answer.body);
    }
    assert_eq!(fx.committed_and_not(), before);
    logged_times(&served, 2);
    drop(served);

    let elsewhere = Hook::start(|_| allow("ed@example.com"));
    let answer = Arc::new(Mutex::new(String::new()));
    let given = Arc::clone(&answer);
    let hook = Hook::start(move |_| Answer::Raw(given.lock().unwrap().clone()));
    let served = Served::start(&fx, &asking(&hook.url()));
    let moved = format!(
        "HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\n\r\n",
        elsewhere.url()
    );
    let long = format!(r#"{{"allow":true{}}}"#, " ".repeat(5000));
    let cases = [
        (response("500 Internal Server Error", ""), "status 500"),
        ("HTTP/1.1 204 No Content\r\n\r\n".to_string(), "status 204"),
        (moved, "status 302"),
        (ok("yes"), "not a JSON object"),
        (ok("[true]"), "not a JSON object"),
        (ok("{}"), "not a JSON object"),
        (ok(r#"{"allow":"true"}"#), "not a JSON object"),
        (ok(r#"{"allow":true,"level":"read"}"#), "not a JSON object"),
        (ok(&long), "longer than 4 KiB"),
        // Without a length: the end of the connection ends it.
        (
            format!("HTTP/1.1 200 OK\r\n\r\n{long}"),
            "longer than 4 KiB",
        ),
        (String::new(), "could not be reached"),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\n{\"allow\":true}".to_string(),
            "broke off its answer",
        ),
    ];
    for (raw, why) in &cases {
        answer.lock().unwrap().clone_from(raw);
        refuses_a_write(&fx, &served, why);
    }
    assert_eq!(hook.asked().len(), cases.len());
    assert_eq!(bodies(&elsewhere.asked()), Vec::<Value>::new());
    logged_times(&served, cases.len());
}

#[cfg(unix)]
#[test]
fn the_hook_s_user_is_the_actor() {
    let fx = Fixture::new();
    trusted_routes(&fx);
    let user = Arc::new(Mutex::new(json!(null)));
    let given = Arc::clone(&user);
    let hook = Hook::start(move |_| {
        Answer::Json(json!({ "allow": true, "user": *given.lock().unwrap() }))
    });
    let served = Served::start(&fx, &asking(&hook.url()));
    let echo = || send(&served, ("GET", "/x/fx/echo/a"), JSON, &Value::Null);
    // `send` claims to be somebody else in `X-Rdm-Actor`.
    let actor = echo();
    assert_eq!(actor.json()["actor"], Value::Null, "{}", actor.body);
    *user.lock().unwrap() = json!("b\u{fc}ller@example.com");
    let actor = echo();
    assert_eq!(actor.json()["actor"], "b\u{fc}ller@example.com");
    let input = json!({ "project": "p", "on": "task/t" });
    let started = send(&served, ("POST", "/ops/review.start"), JSON, &input);
    assert_eq!(started.status, 200, "{}", started.body);
    assert_eq!(
        started.json()["output"]["author"],
        "b\u{fc}ller@example.com"
    );
    for bad in ["", "  ", "ed\nadmin"] {
        *user.lock().unwrap() = json!(bad);
        let answer = echo();
        assert_eq!(answer.status, 403, "{bad:?}: {}", answer.body);
        assert!(answer.body.contains(FAILED), "{bad:?}: {}", answer.body);
    }
}

#[test]
fn a_forwarded_value_is_never_shown() {
    const TOKEN: &str = "hunter2";
    const SESSION: &str = "opensesame";
    let fx = Fixture::new();
    let both = format!("{TOKEN} {SESSION}");
    let answer = Arc::new(Mutex::new(String::new()));
    let given = Arc::clone(&answer);
    let hook = Hook::start(move |_| Answer::Raw(given.lock().unwrap().clone()));
    // The configuration has the URL, so that a request can ask for it there.
    fx.write_global(&format!(
        "[server.access]\nhook = {:?}\nhook_headers = \"Authorization,Cookie\"\n",
        hook.url()
    ));
    let served = Served::start(&fx, &[]);
    let mut shown = String::new();
    let mut ask = |method: &str, path: &str, accept: &str, body: &str, status: u16| {
        let headers = [
            ("Accept", accept),
            ("Content-Type", JSON),
            ("Authorization", &format!("Bearer {TOKEN}")),
            ("Cookie", &format!("session={SESSION}")),
        ];
        let answer = served.request(method, path, &headers, body);
        assert_eq!(answer.status, status, "{path}: {}", answer.body);
        shown.push_str(&format!("{:?}{}", answer.headers, answer.body));
    };
    let echoes = [
        response("500 Internal Server Error", &both),
        response(&format!("500 {both}"), ""),
        ok(&format!("{{\"allow\":true,\"user\":\"{both}")),
        ok(&json!({ "allow": true, &both: both }).to_string()),
        ok(&json!({ "allow": both }).to_string()),
        format!("{both}\r\n\r\n"),
        response("401 Unauthorized", &both),
    ];
    let failures = echoes.len() - 1;
    for echo in echoes {
        *answer.lock().unwrap() = echo;
        for accept in [HTML, JSON] {
            ask("GET", TASK, accept, "", 403);
        }
    }
    *answer.lock().unwrap() = ok(r#"{"allow":true}"#);
    for accept in [HTML, JSON] {
        ask("GET", TASK, accept, "", 200);
        ask("GET", "/ops", accept, "", 200);
        ask("GET", "/nowhere", accept, "", 404);
    }
    ask("PATCH", TASK, JSON, r#"{"tags":["edited"]}"#, 200);
    ask(
        "POST",
        "/ops/config.get",
        JSON,
        r#"{"key":"server.access.hook"}"#,
        200,
    );
    ask("POST", "/ops/config.list", JSON, "{}", 200);
    assert!(shown.contains("/(hidden)"), "the URL was not asked for");
    // What was logged for each failure is there, so it is no wait too short.
    logged_times(&served, 2 * failures);
    shown.push_str(&served.stderr());
    for secret in [TOKEN, SESSION, "swordfish"] {
        assert!(!shown.contains(secret), "{secret}: {shown}");
    }
}

/// Nor when the server does not start.
#[test]
fn a_hook_that_cannot_be_is_refused_without_its_url() {
    let fx = Fixture::new();
    let secret = "https://127.0.0.1:9000/swordfish";
    let headers = ["--access-hook-headers", "Authorization"];
    let flags = [&headers[..], &["--access-hook", secret]].concat();
    let mut said = fx.refuses_to_serve(&flags, &[]);
    assert!(said.contains("must be `http`"), "{said}");
    said += &fx.refuses_to_serve(&headers, &[("RDM_SERVER_ACCESS_HOOK", secret)]);
    for (config, says) in [
        (format!("hook = \"{secret}\"\n"), "must be `http`"),
        (format!("hook = \"{secret}\n"), "config.toml"),
        (format!("hok = \"{secret}\"\n"), "config.toml"),
        (format!("hook_timeout = \"{secret}\"\n"), "expected u64"),
    ] {
        fx.write_global(&format!("[server.access]\n{config}"));
        let refused = fx.refuses_to_serve(&headers, &[]);
        assert!(refused.contains(says), "{refused}");
        said += &refused;
    }
    assert!(!said.contains("swordfish"), "{said}");
}

#[test]
fn a_page_offers_what_the_hook_would_allow() {
    let fx = Fixture::new();
    fx.run_ok(&["config", "set", "remote.default", "origin"]);
    fx.run_ok(&["commit", "--all", "-m", "remote"]);
    let bare = fx.dir("bare.git");
    let (root, bare) = (path_str(fx.root.path()), path_str(&bare));
    let git = |args: &[&str]| fx.sandbox.git(fx.root.path(), args).unwrap();
    git(&["clone", "-q", "--bare", root, bare]);
    git(&["remote", "add", "origin", bare]);
    git(&["fetch", "-q", "origin"]);

    let allowed: Arc<Mutex<Vec<&str>>> = Arc::default();
    let broken = Arc::new(AtomicBool::new(false));
    let (levels, breaks) = (Arc::clone(&allowed), Arc::clone(&broken));
    let hook = Hook::start(move |asked| {
        if breaks.load(Ordering::SeqCst) && asked.body["operation"].is_null() {
            return Answer::Raw(response("500 Internal Server Error", ""));
        }
        let allow = levels.lock().unwrap().contains(&asked.level());
        Answer::Json(json!({ "allow": allow }))
    });
    let url = hook.url();
    let args = [&asking(&url)[..], &["--allow-sync"]].concat();
    let served = Served::start(&fx, &args);
    *allowed.lock().unwrap() = vec!["read", "write"];
    assert_eq!(edit(&served, "edited").status, 200);
    let page = || {
        let page = send(&served, ("GET", TASK), HTML, &Value::Null);
        assert_eq!(page.status, 200, "{}", page.body);
        let offers = |what: &str| page.body.contains(what);
        (offers("data-rdm-commit-button"), offers("data-rdm-pull"))
    };
    for (levels, offered) in [
        (&["read"][..], (false, false)),
        (&["read", "write", "commit"], (true, false)),
        (&["read", "write", "commit", "sync"], (true, true)),
        // A level includes the ones below it.
        (&["read", "sync"], (false, false)),
    ] {
        *allowed.lock().unwrap() = levels.to_vec();
        assert_eq!(page(), offered, "{levels:?}");
    }
    // What a page offers says nothing about what the request for it may do.
    *allowed.lock().unwrap() = vec!["read", "commit"];
    let refused = edit(&served, "refused");
    assert_eq!(refused.status, 403, "{}", refused.body);

    broken.store(true, Ordering::SeqCst);
    assert_eq!(page(), (false, false));
    served.logged(&[WARNING, "status 500"]);
}

/// Eight requests wait for the hook on a server with two threads for them all.
#[test]
fn a_waiting_hook_holds_nobody_else_up() {
    let fx = Fixture::new();
    let hook = Hook::start(|_| Answer::Hold);
    let url = hook.url();
    let args = [&asking(&url)[..], &["--access-hook-timeout", "60"]].concat();
    let threads = [("TOKIO_WORKER_THREADS", "2")];
    let served = Served::start_with_env(&fx, &args, &threads);
    std::thread::scope(|scope| {
        let waiting: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| send(&served, ("GET", TASK), JSON, &Value::Null)))
            .collect();
        hook.wait_for(8);
        assert_eq!(served.get("/healthz", JSON).status, 200);
        assert!(waiting.iter().all(|request| !request.is_finished()));
        hook.release();
        for request in waiting {
            assert_eq!(request.join().unwrap().status, 200);
        }
    });
}

/// The hook is on this machine, and `localhost` is this machine, whatever the
/// environment says.
#[test]
fn proxy_variables_do_not_apply() {
    let fx = Fixture::new();
    let hook = Hook::start(|_| allow("ed@example.com"));
    let nowhere = "http://127.0.0.1:1";
    let proxies = [
        ("HTTP_PROXY", nowhere),
        ("http_proxy", nowhere),
        ("ALL_PROXY", nowhere),
    ];
    let url = hook.url().replace("127.0.0.1", "localhost");
    let served = Served::start_with_env(&fx, &asking(&url), &proxies);
    let answer = send(&served, ("GET", TASK), JSON, &Value::Null);
    assert_eq!(answer.status, 200, "{}", answer.body);
    let asked = hook.asked().remove(0);
    assert!(asked.header("host")[0].starts_with("localhost:"));
}
