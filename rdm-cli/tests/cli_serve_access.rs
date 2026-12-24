//! What a request to `rdm serve` may do: everything without `--access-*`
//! settings, and what a proxy's headers say with them, on the project pages,
//! `/ops` and a trusted executable's routes. Which settings stop the start,
//! and that the plan repo's own are not among them.
//!
//! Every test runs a real `rdm serve` with its own `HOME` and XDG config,
//! cache and data directories ([`Fixture`]), and speaks raw HTTP/1.1 to it.
//! What each level reaches is tested in `rdm-server/tests/access.rs`, and how
//! the settings are read beside `rdm serve`.

#[path = "support/ext_fixture.rs"]
mod ext_fixture;
#[path = "common/sandbox.rs"]
mod sandbox;
#[path = "support/serve.rs"]
mod serve;

use rdm_devtools::ext_fixture::Scenario;
use serde_json::{Value, json};

use ext_fixture::{Fixture, path_str};
use sandbox::git_test_support::git;
use serve::{Response, Served};

const USER: &str = "Tailscale-User-Login";
const CAPABILITIES: &str = "Tailscale-App-Capabilities";
const CAPABILITY: &str = "example.com/cap/rdm";

/// The flags of a server behind a proxy that says what each user may do.
const PROXIED: [&str; 6] = [
    "--access-user-header",
    USER,
    "--access-capability-header",
    CAPABILITIES,
    "--access-capability",
    CAPABILITY,
];

const TASK: &str = "/projects/p/tasks/t";

/// A request the proxy passes on for `ed@example.com`, granted `level`, or
/// nothing.
fn granted(
    served: &Served,
    level: Option<&str>,
    (method, path, body): (&str, &str, &Value),
) -> Response {
    let capabilities = match level {
        Some(level) => json!({ CAPABILITY: [{ "level": level }] }),
        None => json!({}),
    };
    let headers = [
        ("Accept", "application/json"),
        ("Content-Type", "application/json"),
        ("X-Rdm-Actor", "mallory"),
        (USER, "ed@example.com"),
        (CAPABILITIES, &capabilities.to_string()),
    ];
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    served.request(method, path, &headers, &body)
}

/// Installs the executable fixture `fx`, with its routes, and trusts it.
fn trusted_routes(fx: &Fixture) {
    let scenario = Scenario {
        routes: true,
        sneaks: true,
        ..Scenario::new("fx")
    };
    let exe = fx.install("rdm-ext-fx", scenario);
    fx.write_global(&format!(
        "[extensions.trusted.fx]\npath = {:?}\n",
        path_str(&exe)
    ));
}

/// What git says of the plan repo's working tree and its last commit.
fn state_of(fx: &Fixture) -> (String, String) {
    let said = |args: &[&str]| String::from_utf8(git(fx.root.path(), args).stdout).unwrap();
    (
        said(&["status", "--porcelain", "--untracked-files=all"]),
        said(&["log", "-1", "--format=%H %s"]),
    )
}

/// Runs `rdm serve` with `args` and `env`, which must not start, and returns
/// what it says.
fn refused(fx: &Fixture, args: &[&str], env: &[(&str, &str)]) -> String {
    let out = fx
        .rdm()
        .envs(env.iter().copied())
        .args(["serve", "--port", "0"])
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(1), "{args:?} {env:?}: {said}");
    assert!(!said.contains("listening"), "{said}");
    said
}

#[test]
fn without_settings_a_loopback_request_reads_writes_and_commits() {
    let fx = Fixture::new();
    let served = Served::start(&fx, &[]);
    assert!(
        served
            .stderr()
            .contains("rdm serve: every request may read, write and commit"),
        "{}",
        served.stderr()
    );
    let page = served.get(TASK, "text/html");
    assert_eq!(page.status, 200);
    let edit = json!({ "body": "Edited." });
    let edited = served.request(
        "PATCH",
        TASK,
        &[
            ("Accept", "application/json"),
            ("Content-Type", "application/json"),
        ],
        &edit.to_string(),
    );
    assert_eq!(edited.status, 200, "{}", edited.body);
    let page = served.get(TASK, "text/html");
    assert!(page.body.contains("Commit changes"), "{}", page.body);
    let committed = served.post("/ops/repo.commit", &json!({ "message": "edit it" }));
    assert_eq!(committed.status, 200, "{}", committed.body);
    let (dirty, head) = state_of(&fx);
    assert_eq!(dirty, "");
    assert!(head.ends_with(" edit it\n"), "{head}");
}

#[cfg(unix)]
#[test]
fn an_executable_s_routes_need_their_level() {
    let fx = Fixture::new();
    trusted_routes(&fx);
    let served = Served::start(&fx, &PROXIED);
    let none = Value::Null;
    let new = |slug: &str| json!({ "slug": slug, "title": "New" });
    let nested = |slug: &str| {
        let input = json!({ "project": "p", "slug": slug, "title": "New" });
        json!({ "op": "task.create", "input": input })
    };
    let read = json!({ "op": "task.show", "input": { "project": "p", "slug": "t" } });
    let order = ["read", "write", "commit", "sync"];
    for has in [
        None,
        Some("read"),
        Some("write"),
        Some("commit"),
        Some("sync"),
    ] {
        let slug = has.unwrap_or("none");
        for (request, needs, status) in [
            (("GET", "/x/fx/echo/a", &none), "read", 200),
            (("GET", "/x/fx/app.js", &none), "read", 200),
            (("GET", TASK, &none), "read", 200),
            (("GET", "/ops", &none), "read", 200),
            (("GET", "/projects/p/docs/task/t", &none), "read", 200),
            (("GET", "/x/fx/none", &none), "read", 404),
            (("PATCH", TASK, &json!({ "title": slug })), "write", 200),
            (("POST", "/x/fx/tasks?project=p", &new(slug)), "write", 201),
            (
                ("POST", "/x/fx/nested", &nested(&format!("n-{slug}"))),
                "write",
                200,
            ),
            // Its operation declares that it writes, so it needs `write` to
            // run at all.
            (("POST", "/x/fx/nested", &read), "write", 200),
        ] {
            let what = format!("{} {} with {has:?}", request.0, request.1);
            let answer = granted(&served, has, request);
            let rank = |level: &str| order.iter().position(|known| *known == level);
            let lacks = match has {
                None => Some("read"),
                Some(has) => (rank(has) < rank(needs)).then_some(needs),
            };
            let Some(lacks) = lacks else {
                assert_eq!(answer.status, status, "{what}: {}", answer.body);
                continue;
            };
            assert_eq!(answer.status, 403, "{what}: {}", answer.body);
            let named = format!("needs the `{lacks}` level");
            assert!(answer.body.contains(&named), "{what}: {}", answer.body);
        }
    }
}

#[cfg(unix)]
#[test]
fn an_executable_s_write_from_a_read_only_route_is_refused() {
    let fx = Fixture::new();
    trusted_routes(&fx);
    let served = Served::start(&fx, &PROXIED);
    let before = state_of(&fx);
    for path in ["/x/fx/sneak", "/x/fx/sneak?swallow"] {
        let answer = granted(&served, Some("read"), ("GET", path, &Value::Null));
        assert_eq!(answer.status, 403, "{path}: {}", answer.body);
        assert!(
            answer.body.contains("needs the `write` level"),
            "{path}: {}",
            answer.body
        );
        assert_eq!(answer.header("x-rdm-staged"), None);
    }
    assert_eq!(state_of(&fx), before, "something was written");
}

#[cfg(unix)]
#[test]
fn an_executable_is_told_the_proxy_s_user() {
    let fx = Fixture::new();
    trusted_routes(&fx);
    let served = Served::start(&fx, &PROXIED);
    // `granted` claims to be somebody else in `X-Rdm-Actor`.
    let echo = granted(&served, Some("read"), ("GET", "/x/fx/echo/a", &Value::Null));
    assert_eq!(echo.json()["actor"], "ed@example.com", "{}", echo.body);
    let echo = granted(
        &served,
        Some("read"),
        ("POST", "/ops/fx.echo", &json!({ "text": "a" })),
    );
    assert_eq!(echo.json()["output"]["actor"], "ed@example.com");
    // Nobody but the proxy is asked who calls.
    let claimed = served.request("GET", "/x/fx/echo/a", &[("X-Rdm-Actor", "mallory")], "");
    assert_eq!(claimed.status, 403, "{}", claimed.body);
}

/// What a write records of who made it is the proxy's user too.
#[test]
fn a_write_is_the_proxy_s_user_s() {
    let fx = Fixture::new();
    let served = Served::start(&fx, &PROXIED);
    let input = json!({ "project": "p", "on": "task/t" });
    let started = granted(
        &served,
        Some("write"),
        ("POST", "/ops/review.start", &input),
    );
    assert_eq!(started.status, 200, "{}", started.body);
    assert_eq!(started.json()["output"]["author"], "ed@example.com");
}

/// A header that could not be read is named in the log, without its value.
#[test]
fn an_unreadable_header_is_logged_without_its_value() {
    let fx = Fixture::new();
    let served = Served::start(&fx, &PROXIED);
    let headers = [(USER, "ed@example.com"), (CAPABILITIES, "{\"hunter2\"")];
    let answer = served.request("GET", "/ops", &headers, "");
    assert_eq!(answer.status, 403);
    let warned = || {
        let said = served.stderr();
        said.lines()
            .any(|line| line.starts_with("WARN: ") && line.contains(CAPABILITIES))
    };
    // It is written before the answer, but read here by another thread.
    let asked = std::time::Instant::now();
    while !warned() {
        assert!(asked.elapsed().as_secs() < 30, "{}", served.stderr());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for secret in ["hunter2", "ed@example"] {
        assert!(!served.stderr().contains(secret), "{}", served.stderr());
        assert!(!answer.body.contains(secret), "{}", answer.body);
    }
}

#[test]
fn proxy_headers_need_a_loopback_bind() {
    let fx = Fixture::new();
    for bind in ["0.0.0.0", "::", "192.0.2.1", "rdm.example"] {
        let args = [&PROXIED[..], &["--bind", bind]].concat();
        let said = refused(&fx, &args, &[]);
        assert!(
            said.contains("only believed on a loopback bind") && said.contains("--bind 127.0.0.1"),
            "{bind}: {said}"
        );
    }
}

#[test]
fn access_settings_that_make_no_sense_stop_the_start() {
    let fx = Fixture::new();
    for (args, env, says) in [
        (&["--access-level", "read"][..], &[][..], "--access-level"),
        (&[], &[("RDM_SERVER_ACCESS_LEVEL", "read")], "LEVEL"),
        (&["--access-user-header", USER], &[], "what a user may do"),
        (
            &["--access-user-header", "Host", "--access-level", "read"],
            &[],
            "`Host`",
        ),
        (
            &["--access-user-header", USER, "--access-level", "all"],
            &[],
            "read, write, commit, sync",
        ),
        (
            &[],
            &[("RDM_SERVER_ACCESS_USER_HEADER", "")],
            "RDM_SERVER_ACCESS_USER_HEADER",
        ),
        (
            &["--access-user-header", USER, "--access-level", "read"],
            &[("RDM_SERVER_ACCESS_LEVEL", " ")],
            "RDM_SERVER_ACCESS_LEVEL",
        ),
    ] {
        let said = refused(&fx, args, env);
        assert!(said.contains(says), "{args:?} {env:?}: {said}");
    }
}

/// Whether a user the proxy names, and no more, may write to `served`.
fn may_write(served: &Served) -> bool {
    let input = json!({ "project": "p", "slug": "t", "title": "T" }).to_string();
    let headers = [
        (USER, "ed@example.com"),
        ("Content-Type", "application/json"),
    ];
    let answer = served.request("POST", "/ops/task.update", &headers, &input);
    match answer.status {
        200 => true,
        403 => false,
        other => panic!("{other}: {}", answer.body),
    }
}

#[test]
fn a_flag_wins_over_a_variable_over_the_user_s_configuration() {
    let fx = Fixture::new();
    fx.write_global(&format!(
        "[server.access]\nuser_header = \"{USER}\"\nlevel = \"read\"\n"
    ));
    let served = Served::start(&fx, &[]);
    assert!(
        served
            .stderr()
            .contains("access from the proxy header `Tailscale-User-Login`, level `read`"),
        "{}",
        served.stderr()
    );
    assert_eq!(served.get("/ops", "*/*").status, 403, "nobody is named");
    assert!(!may_write(&served));
    drop(served);

    let write = [("RDM_SERVER_ACCESS_LEVEL", "write")];
    assert!(may_write(&Served::start_with_env(&fx, &[], &write)));
    let read = ["--access-level", "read"];
    assert!(!may_write(&Served::start_with_env(&fx, &read, &write)));
}

#[test]
fn a_user_configuration_that_cannot_be_read_stops_the_start() {
    let fx = Fixture::new();
    for broken in [
        "[server.access\n".to_string(),
        // One letter from restricting the server.
        format!("[server.access]\nuser_heade = \"{USER}\"\nlevel = \"read\"\n"),
        format!("[server.acces]\nuser_header = \"{USER}\"\nlevel = \"read\"\n"),
        "default_format = \"xml\"\n".to_string(),
    ] {
        fx.write_global(&broken);
        let said = refused(&fx, &[], &[]);
        assert!(said.contains("config.toml"), "{broken}: {said}");
        // Not even with settings of its own: which of them win is not known.
        refused(
            &fx,
            &["--access-user-header", USER, "--access-level", "read"],
            &[],
        );
    }
}

/// As root the mode has no effect, so there is nothing to test.
#[cfg(unix)]
#[test]
fn a_user_configuration_that_may_not_be_read_stops_the_start() {
    use std::os::unix::fs::PermissionsExt;

    let fx = Fixture::new();
    fx.write_global("");
    let global = fx.global_config();
    let mode = |path: &std::path::Path, bits| {
        std::fs::set_permissions(path, PermissionsExt::from_mode(bits)).unwrap();
    };
    mode(&global, 0o000);
    if std::fs::read(&global).is_ok() {
        return;
    }
    assert!(refused(&fx, &[], &[]).contains("config.toml"));
    mode(&global, 0o600);
    // Nor one that cannot even be told to exist.
    let dir = global.parent().unwrap();
    mode(dir, 0o000);
    let said = refused(&fx, &[], &[]);
    mode(dir, 0o700);
    assert!(said.contains("config.toml"), "{said}");
}

#[test]
fn access_settings_in_the_plan_repo_are_ignored_with_a_warning() {
    let fx = Fixture::new();
    let warned = |served: &Served, keys: &[&str]| {
        let said = served.stderr();
        let warning = said
            .lines()
            .find(|line| line.starts_with("WARN: rdm.toml sets "))
            .unwrap_or_else(|| panic!("{said}"));
        assert!(warning.contains("no effect"), "{warning}");
        assert!(warning.contains("never by the plan repo"), "{warning}");
        for key in keys {
            assert!(warning.contains(key), "{warning}");
        }
    };
    // They restrict no open server...
    fx.set_rdm_toml_extra(&format!(
        "[server.access]\nuser_header = \"{USER}\"\nlevel = \"read\"\n"
    ));
    let served = Served::start(&fx, &[]);
    warned(
        &served,
        &["server.access.level", "server.access.user_header"],
    );
    assert!(served.stderr().contains("every request may"));
    let edit = json!({ "project": "p", "slug": "t", "title": "T" });
    assert_eq!(served.post("/ops/task.update", &edit).status, 200);
    drop(served);

    // ...and open no restricted one, nor complete half a configuration.
    fx.set_rdm_toml_extra("[server.access]\nlevel = \"sync\"\n");
    let read = ["--access-user-header", USER, "--access-level", "read"];
    let served = Served::start(&fx, &read);
    warned(&served, &["server.access.level"]);
    assert!(!may_write(&served));
    drop(served);
    refused(&fx, &["--access-user-header", USER], &[]);
}
