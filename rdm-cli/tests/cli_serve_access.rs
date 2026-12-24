//! What a request to `rdm serve` may do: everything without `--access-*`
//! settings, and what a proxy's headers or a Cloudflare Access token say with
//! them, on the project pages, `/ops` and a trusted executable's routes. Which
//! settings stop the start,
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

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

use ext_fixture::{Fixture, path_str, trusted_routes};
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

/// The header Cloudflare Access passes its token in.
const TOKEN: &str = "Cf-Access-Jwt-Assertion";

/// The flags of a server behind Cloudflare Access, whose users may write.
const CLOUDFLARE: [&str; 3] = ["--access-cloudflare", "--access-level", "write"];

const TASK: &str = "/projects/p/tasks/t";

/// A token with `payload`, which nobody signed.
fn token(payload: &Value) -> String {
    let encoded = |text: &str| URL_SAFE_NO_PAD.encode(text);
    let header = json!({ "alg": "RS256", "kid": "k", "typ": "JWT" }).to_string();
    let payload = payload.to_string();
    [&header, &payload, "signature"].map(encoded).join(".")
}

/// A request for JSON that Cloudflare Access passes on with each of `tokens`,
/// and that claims to be somebody else's.
fn with_tokens(
    served: &Served,
    tokens: &[&str],
    (method, path, body): (&str, &str, &Value),
) -> Response {
    let mut headers = vec![
        ("Accept", "application/json"),
        ("Content-Type", "application/json"),
        ("X-Rdm-Actor", "mallory"),
    ];
    headers.extend(tokens.iter().map(|token| (TOKEN, *token)));
    served.request(method, path, &headers, &body.to_string())
}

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
    let (dirty, head) = fx.committed_and_not();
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
    let before = fx.committed_and_not();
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
    assert_eq!(fx.committed_and_not(), before, "something was written");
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

/// A tour and the citations hold text of the source repository: `read` is
/// enough for them, and without it there is none of it.
#[test]
fn the_source_a_tour_shows_takes_read() {
    let fx = Fixture::new();
    let source = fx.dir("source");
    std::fs::create_dir_all(source.join("docs")).unwrap();
    std::fs::write(source.join("docs/door.md"), "# Door\n").unwrap();
    git(&source, &["init", "-b", "main"]);
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "-m", "door"]);
    let code = "// docs/door.md#door: sesame opens it.\nfn open() {}\n";
    std::fs::write(source.join("door.rs"), code).unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "-m", "open"]);
    fx.run_ok(&["project", "update", "p", "--source-repo", path_str(&source)]);
    let served = Served::start(&fx, &PROXIED);

    let none = Value::Null;
    let range = json!({ "project": "p", "base": "main~1", "head": "main" });
    let page = "/x/citations/projects/p/tour?base=main~1&head=main";
    for request in [
        ("GET", page, &none),
        ("POST", "/ops/tour.show", &range),
        ("POST", "/ops/citation.list", &json!({ "project": "p" })),
        (
            "POST",
            "/ops/citation.from",
            &json!({ "project": "p", "path": "door.rs" }),
        ),
        (
            "POST",
            "/ops/citation.to",
            &json!({ "project": "p", "target": "docs/door.md#door" }),
        ),
    ] {
        let refused = granted(&served, None, request);
        assert_eq!(refused.status, 403, "{request:?}: {}", refused.body);
        assert!(!refused.body.contains("sesame"), "{}", refused.body);
        let shown = granted(&served, Some("read"), request);
        assert_eq!(shown.status, 200, "{request:?}: {}", shown.body);
        assert!(shown.body.contains("sesame"), "{request:?}: {}", shown.body);
    }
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
    served.logged(&["WARN: ", CAPABILITIES]);
    for secret in ["hunter2", "ed@example"] {
        assert!(!served.stderr().contains(secret), "{}", served.stderr());
        assert!(!answer.body.contains(secret), "{}", answer.body);
    }
}

#[test]
fn a_cloudflare_user_has_the_operator_s_level() {
    let fx = Fixture::new();
    let served = Served::start(&fx, &CLOUDFLARE);
    served.logged(&[
        "rdm serve: access from the Cloudflare Access token, level `write` for every user",
        "cloudflared must validate it",
    ]);
    // It expired long ago: the tunnel is trusted to have checked that.
    let token = token(&json!({ "email": "ed@example.com", "type": "app", "exp": 1 }));
    let ask = |request| with_tokens(&served, &[&token], request);
    let edit = json!({ "body": "Edited." });
    let edited = ask(("PATCH", TASK, &edit));
    assert_eq!(edited.status, 200, "{}", edited.body);
    let input = json!({ "project": "p", "on": "task/t" });
    let started = ask(("POST", "/ops/review.start", &input));
    assert_eq!(started.status, 200, "{}", started.body);
    assert_eq!(started.json()["output"]["author"], "ed@example.com");
    let before = fx.committed_and_not();
    let message = json!({ "message": "m" });
    let commit = ask(("POST", "/ops/repo.commit", &message));
    assert_eq!(commit.status, 403, "{}", commit.body);
    assert!(commit.body.contains("needs the `commit` level"));
    assert_eq!(fx.committed_and_not(), before);
}

#[test]
fn a_request_without_a_usable_token_is_refused() {
    let fx = Fixture::new();
    let served = Served::start(&fx, &CLOUDFLARE);
    let before = fx.committed_and_not();
    let good = token(&json!({ "email": "ed@example.com" }));
    let service = token(&json!({ "common_name": "e367.access", "sub": "", "type": "app" }));
    let edit = json!({ "tags": ["edited"] });
    let new = json!({ "project": "p", "slug": "new", "title": "New" });
    for (tokens, says) in [
        (&[][..], "carries no Cloudflare Access token"),
        (&["garbage"], "could not read this request's"),
        (&[&good, &good], "could not read this request's"),
        (&[&service], "names no user"),
    ] {
        for request in [
            ("GET", TASK, &Value::Null),
            ("PATCH", TASK, &edit),
            ("POST", "/ops/task.create", &new),
        ] {
            let answer = with_tokens(&served, tokens, request);
            assert_eq!(answer.status, 403, "{says}: {}", answer.body);
            assert!(answer.body.contains(says), "{says}: {}", answer.body);
        }
    }
    assert_eq!(fx.committed_and_not(), before, "something was written");
}

#[test]
fn a_token_is_never_shown() {
    let fx = Fixture::new();
    let served = Served::start(&fx, &CLOUDFLARE);
    let good = token(&json!({ "email": "ed@example.com", "custom": "hunter2" }));
    let bad = format!("{}.more", good);
    let mut said = String::new();
    for token in [&good, &bad] {
        for (accept, path) in [
            ("text/html", TASK),
            ("application/json", TASK),
            ("application/json", "/ops"),
            ("text/html", "/nowhere"),
        ] {
            let answer = served.request("GET", path, &[("Accept", accept), (TOKEN, token)], "");
            assert_eq!(answer.status == 403, *token == bad, "{}", answer.body);
            said.push_str(&format!("{:?}{}", answer.headers, answer.body));
        }
    }
    served.logged(&["WARN: ", TOKEN]);
    said.push_str(&served.stderr());
    for secret in good.split('.').chain(["hunter2"]) {
        assert!(!said.contains(secret), "{secret}: {said}");
    }
}

#[test]
fn proxy_headers_need_a_loopback_bind() {
    let fx = Fixture::new();
    for proxied in [&PROXIED[..], &CLOUDFLARE] {
        for bind in ["0.0.0.0", "::", "192.0.2.1", "rdm.example"] {
            let args = [proxied, &["--bind", bind]].concat();
            let said = fx.refuses_to_serve(&args, &[]);
            assert!(
                said.contains("only believed on a loopback bind")
                    && said.contains("--bind 127.0.0.1"),
                "{bind}: {said}"
            );
        }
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
        (&["--access-cloudflare"], &[], "--access-level too"),
        (
            &CLOUDFLARE,
            &[("RDM_SERVER_ACCESS_USER_HEADER", USER)],
            "set one of them",
        ),
        (
            &CLOUDFLARE,
            &[("RDM_SERVER_ACCESS_CLOUDFLARE", "yes")],
            "RDM_SERVER_ACCESS_CLOUDFLARE",
        ),
    ] {
        let said = fx.refuses_to_serve(args, env);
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
        let said = fx.refuses_to_serve(&[], &[]);
        assert!(said.contains("config.toml"), "{broken}: {said}");
        // Not even with settings of its own: which of them win is not known.
        fx.refuses_to_serve(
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
    assert!(fx.refuses_to_serve(&[], &[]).contains("config.toml"));
    mode(&global, 0o600);
    // Nor one that cannot even be told to exist.
    let dir = global.parent().unwrap();
    mode(dir, 0o000);
    let said = fx.refuses_to_serve(&[], &[]);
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
    fx.refuses_to_serve(&["--access-user-header", USER], &[]);
}
