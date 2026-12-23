//! The test extensions the server's own suites and unit tests are served
//! with: the server names no extension, so none of the first-party ones is
//! needed to test it.
//!
//! - [`Notes`] (`notes`) declares the kind `note`; operations that write,
//!   read and relay notes; and routes and assets.
//! - [`Sections`] (`sections`) declares the kind `section`, whose id has two
//!   segments, and the operations a server must not serve. A route of
//!   `notes` reaches them through the host, `notes` itself only once: an
//!   extension cannot be called again by what it calls.
//! - [`Hop`] (`hop`) relays a call, one level down.
//! - [`Guard`] (`guard`) refuses a note titled `forbidden`, before it is
//!   written or when the changeset is validated.
//! - [`OnePage`] serves one page, to collide with.
//! - [`Gate`] (`gate`) stops a call part-way until the test lets it go on,
//!   so requests overlap where the test says and not by chance.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use rdm_host::http::{request_schema, response_schema};
use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    AdapterHints, AssetSpec, ErrorClass, Event, EventDetail, EventName, Extension, ExtensionError,
    ExtensionHost, ExtensionHostBuilder, Host, HttpBody, Manifest, OperationSpec, PageOf, Reason,
    RouteMethod, RouteRequest, RouteResponse, RouteSpec, SetCookie, Subscription, Verdict,
};
use rdm_kernel::Doc;
use rdm_kernel::kind::{
    Backlink, DocRef, KindHooks, KindSpec, Layout, Lifecycle, ReferenceField, Roles, StatusValue,
};
use rdm_server::host::ServerHost;
use rdm_server::source_repo::names_a_remote;
use serde_json::{Value, json};

/// The bytes of `logo.png`, which are not UTF-8.
pub const LOGO: &[u8] = &[0x89, b'P', b'N', b'G', 0, 0xff, 0xfe];

/// The text of `app.js`.
pub const APP_JS: &str = "console.log(\"notes\");\n";

/// The server host of [`Notes`], [`Sections`], [`Hop`] and, with `git`, the
/// plan-repo operations.
pub fn host() -> ServerHost {
    host_with(Vec::new)
}

/// [`host`]'s extensions, then the ones `extra` makes.
pub fn host_with(
    extra: impl Fn() -> Vec<Box<dyn Extension>> + Send + Sync + 'static,
) -> ServerHost {
    ServerHost::new(move || {
        let mut builder = builder();
        for extension in extra() {
            builder = builder.extension(extension);
        }
        builder
    })
}

/// A builder over the base registry, with what [`host`] holds.
fn builder() -> ExtensionHostBuilder<'static> {
    let builder = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(Notes))
        .extension(Box::new(Sections))
        .extension(Box::new(Hop));
    #[cfg(feature = "git")]
    let builder = builder.repo_operations();
    builder
}

/// A manifest of `name` that declares nothing.
pub fn manifest(name: &str) -> Manifest {
    Manifest {
        name: name.to_string(),
        version: Version::new(1, 0, 0),
        api: VersionReq::parse("^0.1.8").unwrap(),
        requires: BTreeMap::new(),
        operations: Vec::new(),
        subscriptions: Vec::new(),
        routes: Vec::new(),
        assets: Vec::new(),
        slots: Vec::new(),
        fields: Vec::new(),
    }
}

/// An operation taking `input`'s properties, all optional but `required`.
fn operation(name: &str, mutates: bool, properties: Value, required: &[&str]) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: format!("The {name} operation"),
        input: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
        output: json!({}),
        mutates,
        hints: AdapterHints::default(),
        renders: Vec::new(),
        view: false,
    }
}

/// An operation that serves a route.
fn page_operation(name: &str, mutates: bool) -> OperationSpec {
    OperationSpec {
        input: request_schema(),
        output: response_schema(),
        ..operation(name, mutates, json!({}), &[])
    }
}

/// Refused input.
fn invalid(message: impl Into<String>) -> ExtensionError {
    ExtensionError::new("notes.invalid", message, ErrorClass::InvalidInput)
}

/// The string property `key` of `input`, empty when absent.
fn text<'a>(input: &'a Value, key: &str) -> &'a str {
    input[key].as_str().unwrap_or_default()
}

/// The `notes` extension.
pub struct Notes;

/// The kind `note`: a title, a status, and the note it follows.
const NOTE: KindSpec = KindSpec {
    name: "note",
    id: "{note}",
    layouts: &[Layout {
        name: "active",
        template: "projects/{project}/notes/{note}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
        status: Some("status"),
        searchable: true,
        ref_keys: &[],
        commit: None,
        statuses: &[
            StatusValue {
                value: "open",
                stage: Lifecycle::Pending,
            },
            StatusValue {
                value: "done",
                stage: Lifecycle::Done,
            },
        ],
    },
    references: &[ReferenceField {
        field: "follows",
        rel: "follows",
        relative: "note/{value}",
        backlinks: Backlink::Onward,
        link_floor: false,
    }],
    view_check: None,
    hooks: KindHooks::NONE,
    parts: None,
};

/// The kind `section`, below a note.
const SECTION: KindSpec = KindSpec {
    name: "section",
    id: "{note}/{section}",
    layouts: &[Layout {
        name: "active",
        template: "projects/{project}/sections/{note}/{section}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
        status: None,
        searchable: false,
        ref_keys: &[],
        commit: None,
        statuses: &[],
    },
    references: &[],
    view_check: None,
    hooks: KindHooks::NONE,
    parts: None,
};

impl Extension for Notes {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let string = || json!({ "type": "string" });
        let note = json!({
            "project": string(), "slug": { "type": "string", "minLength": 1 },
            "title": string(), "body": string(),
            "status": { "type": "string", "enum": ["open", "done"] }, "follows": string(),
        });
        Ok(Manifest {
            operations: vec![
                operation(
                    "note.create",
                    true,
                    note.clone(),
                    &["project", "slug", "title"],
                ),
                operation("note.update", true, note, &["project", "slug"]),
                operation(
                    "note.show",
                    false,
                    json!({ "project": string(), "slug": string() }),
                    &["project", "slug"],
                ),
                operation(
                    "note.list",
                    false,
                    json!({ "project": string() }),
                    &["project"],
                ),
                operation(
                    "note.relay",
                    true,
                    json!({ "op": string(), "input": { "type": "object" } }),
                    &["op", "input"],
                ),
                operation("note.sign", false, json!({}), &[]),
                page_operation("note.page", false),
                page_operation("note.create-page", true),
                page_operation("note.update-page", true),
                page_operation("note.relay-page", true),
                page_operation("note.echo-page", false),
            ],
            routes: vec![
                RouteSpec::new(
                    RouteMethod::Get,
                    "/projects/{project}/notes/{note}",
                    "note.page",
                )
                .page(PageOf::Document("note".to_string())),
                RouteSpec::new(
                    RouteMethod::Post,
                    "/projects/{project}/notes",
                    "note.create-page",
                ),
                RouteSpec::new(
                    RouteMethod::Patch,
                    "/projects/{project}/notes/{note}",
                    "note.update-page",
                )
                .produces(&["application/json"]),
                RouteSpec::new(
                    RouteMethod::Post,
                    "/projects/{project}/relay",
                    "note.relay-page",
                )
                .produces(&["application/json"]),
                RouteSpec::new(RouteMethod::Get, "/echo", "note.echo-page")
                    .produces(&["application/json"])
                    .cookie("notes_seen"),
                RouteSpec::new(
                    RouteMethod::Post,
                    "/projects/{project}/echo",
                    "note.echo-page",
                )
                .produces(&["application/json"])
                .cookie("notes_seen")
                .context("gate.override", "override_gate"),
                RouteSpec::new(RouteMethod::Post, "/mirror", "note.echo-page"),
                RouteSpec::new(RouteMethod::Get, "/moved", "note.echo-page"),
                RouteSpec::new(RouteMethod::Post, "/moved", "note.echo-page"),
            ],
            assets: vec![
                AssetSpec::text("/app.js", "text/javascript; charset=utf-8", APP_JS).max_age(3600),
                AssetSpec::bytes("/logo.png", "image/png", LOGO),
            ],
            ..manifest("notes")
        })
    }

    fn kinds(&self) -> Vec<KindSpec> {
        vec![NOTE]
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        match op {
            "note.create" | "note.update" => write_note(op, &input, host),
            "note.show" => show(text(&input, "project"), text(&input, "slug"), host),
            "note.list" => Ok(host.call(
                "doc.list",
                json!({ "project": text(&input, "project"), "kinds": ["note"] }),
            )?),
            "note.relay" => Ok(host.call(text(&input, "op"), input["input"].clone())?),
            "note.sign" => match host.context().actor() {
                Some(actor) => Ok(json!({ "author": actor })),
                None => Err(invalid("nobody is calling")),
            },
            _ => {
                let request: RouteRequest = serde_json::from_value(input)
                    .map_err(|err| invalid(format!("it is no request: {err}")))?;
                let response = match op {
                    "note.page" => note_page(&request, host)?,
                    "note.create-page" => create_page(&request, host)?,
                    "note.update-page" => {
                        let mut note = json_body(&request)?;
                        note["project"] = json!(request.params["project"]);
                        note["slug"] = json!(request.params["note"]);
                        let note = write_note("note.update", &note, host)?;
                        RouteResponse::new(200).body("application/json", note.to_string())
                    }
                    "note.relay-page" => {
                        let asked = json_body(&request)?;
                        let output = host.call(text(&asked, "op"), asked["input"].clone())?;
                        RouteResponse::new(200).body("application/json", output.to_string())
                    }
                    _ => echo(&request, host),
                };
                Ok(json!(response))
            }
        }
    }
}

/// The `sections` extension.
pub struct Sections;

impl Extension for Sections {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let string = || json!({ "type": "string" });
        let mut local = operation("section.local", true, json!({}), &[]);
        local.hints.local = true;
        Ok(Manifest {
            operations: vec![
                operation(
                    "section.create",
                    true,
                    json!({ "project": string(), "note": string(), "slug": string() }),
                    &["project", "note", "slug"],
                ),
                local,
                operation(
                    "project.update",
                    true,
                    json!({ "project": string(), "source_repo": string() }),
                    &["project"],
                ),
            ],
            ..manifest("sections")
        })
    }

    fn kinds(&self) -> Vec<KindSpec> {
        vec![SECTION]
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        match op {
            "section.create" => {
                let id = format!("{}/{}", text(&input, "note"), text(&input, "slug"));
                let doc = document(&[("title", text(&input, "slug"))], "A section.\n")?;
                host.put(text(&input, "project"), &DocRef::new("section", &id), &doc)?;
                Ok(json!({ "id": id }))
            }
            "section.local" => Ok(json!("ran on the server's machine")),
            // Stands in for the projects extension's: what it was given is
            // written, so a call that got this far leaves a trace.
            _ => {
                let source = text(&input, "source_repo");
                let doc = document(&[("title", "The source")], source)?;
                host.put(
                    text(&input, "project"),
                    &DocRef::new("section", "demo/source"),
                    &doc,
                )?;
                Ok(json!({ "source_repo": source, "remote": names_a_remote(source) }))
            }
        }
    }
}

/// The `hop` extension, whose operation calls another.
pub struct Hop;

impl Extension for Hop {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let relay = json!({ "op": { "type": "string" }, "input": { "type": "object" } });
        Ok(Manifest {
            operations: vec![operation("hop.relay", true, relay, &["op", "input"])],
            ..manifest("hop")
        })
    }

    fn call(
        &mut self,
        _: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        Ok(host.call(text(&input, "op"), input["input"].clone())?)
    }
}

/// A document of string `fields` and `body`.
fn document(fields: &[(&str, &str)], body: &str) -> Result<Doc, ExtensionError> {
    let mut text = "---\n".to_string();
    for (key, value) in fields {
        text.push_str(&format!("{key}: {}\n", json!(value)));
    }
    text.push_str(&format!("---\n{body}"));
    Doc::parse(&text).map_err(|err| invalid(err.to_string()))
}

/// Creates or updates a note.
fn write_note(op: &str, input: &Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
    let (project, slug) = (text(input, "project"), text(input, "slug"));
    let before = show(project, slug, host);
    let mut note = match (op, before) {
        ("note.create", Ok(_)) => {
            return Err(ExtensionError::new(
                "notes.exists",
                format!("note `{slug}` exists already"),
                ErrorClass::Conflict,
            ));
        }
        ("note.create", Err(_)) => json!({ "status": "open", "body": "" }),
        (_, before) => before?,
    };
    for (key, value) in input.as_object().into_iter().flatten() {
        note[key] = value.clone();
    }
    let mut fields = vec![
        ("title", text(&note, "title")),
        ("status", text(&note, "status")),
    ];
    if note["follows"].is_string() {
        fields.push(("follows", text(&note, "follows")));
    }
    let doc = document(&fields, text(&note, "body"))?;
    host.put(project, &DocRef::new("note", slug), &doc)?;
    show(project, slug, host)
}

/// The note `slug`: its slug, title, status and body.
fn show(project: &str, slug: &str, host: &dyn Host) -> Result<Value, ExtensionError> {
    let doc = host
        .get(project, &DocRef::new("note", slug), None)?
        .ok_or_else(|| {
            ExtensionError::new(
                "notes.not-found",
                format!("no note `{slug}`"),
                ErrorClass::NotFound,
            )
        })?;
    let field = |key: &str| rdm_kernel::query::scalar(&doc, key).ok().flatten();
    let mut note = json!({
        "slug": slug,
        "title": field("title"),
        "status": field("status"),
        "body": doc.body(),
    });
    if let Some(follows) = field("follows") {
        note["follows"] = json!(follows);
    }
    Ok(note)
}

/// The request's body as JSON.
fn json_body(request: &RouteRequest) -> Result<Value, ExtensionError> {
    let bytes = match &request.body {
        Some(body) => body.bytes().map_err(invalid)?,
        None => return Err(invalid("a body is required")),
    };
    serde_json::from_slice(&bytes).map_err(|err| invalid(err.to_string()))
}

/// `GET /projects/{project}/notes/{note}`: the note, as JSON or a page.
fn note_page(request: &RouteRequest, host: &mut dyn Host) -> Result<RouteResponse, ExtensionError> {
    let (project, slug) = (&request.params["project"], &request.params["note"]);
    let note = show(project, slug, host)?;
    let response = RouteResponse::new(200);
    Ok(match request.media_type.as_str() {
        "text/html" => {
            let page = format!(
                "<h1>{}</h1><script src=\"{}/app.js\"></script><a href=\"{}\">itself</a>",
                text(&note, "title"),
                request.mount,
                request
                    .pages
                    .document(project, &DocRef::new("note", slug.as_str())),
            );
            response.body("text/html; charset=utf-8", page)
        }
        media_type => response.body(media_type, note.to_string()),
    })
}

/// `POST /projects/{project}/notes`: creates the note its JSON body names
/// and the section `<note>/intro`, answering 201 — or, when the body has a
/// `status_code`, that status after both writes.
fn create_page(
    request: &RouteRequest,
    host: &mut dyn Host,
) -> Result<RouteResponse, ExtensionError> {
    let project = &request.params["project"];
    let mut note = json_body(request)?;
    let status = note
        .as_object_mut()
        .and_then(|note| note.remove("status_code"))
        .and_then(|status| status.as_u64())
        .unwrap_or(201);
    note["project"] = json!(project);
    let created = write_note("note.create", &note, host)?;
    let slug = text(&created, "slug");
    host.call(
        "section.create",
        json!({ "project": project, "note": slug, "slug": "intro" }),
    )?;
    let href = request.pages.document(project, &DocRef::new("note", slug));
    Ok(RouteResponse::new(status as u16)
        .header("location", href)
        .body("application/json", created.to_string()))
}

/// What the route was asked and called with, as JSON; `/mirror` answers the
/// body it was sent, and `/moved` redirects to the query's `to`.
fn echo(request: &RouteRequest, host: &mut dyn Host) -> RouteResponse {
    if request.path.ends_with("/mirror") {
        return RouteResponse {
            body: request.body.clone().map(|body| HttpBody {
                media_type: body
                    .media_type
                    .or_else(|| Some("application/octet-stream".to_string())),
                ..body
            }),
            ..RouteResponse::new(200)
        };
    }
    if request.path.ends_with("/moved") {
        let to = request.query.iter().find(|(name, _)| name == "to");
        return RouteResponse::redirect(to.map(|(_, to)| to.as_str()).unwrap_or("/ops"));
    }
    let source = host
        .repo_location(rdm_host::RepoRole::Source)
        .and_then(Result::ok)
        .map(|location| location.path);
    let seen = json!({
        "request": request,
        "actor": host.context().actor(),
        "override": host.context().get("gate.override"),
        "source": source,
    });
    RouteResponse::new(200)
        .cookie(SetCookie {
            name: "notes_seen".to_string(),
            value: "a b;c".to_string(),
            max_age: Some(60),
        })
        .body("application/json", seen.to_string())
}

/// The `guard` extension: refuses a note titled `forbidden` when `event`
/// tells it of one.
pub struct Guard(pub EventName);

impl Extension for Guard {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(Manifest {
            subscriptions: vec![Subscription {
                event: self.0,
                kinds: vec!["note".to_string()],
                detail: EventDetail::Full,
            }],
            ..manifest("guard")
        })
    }

    fn call(&mut self, op: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Err(invalid(format!("no operation {op}")))
    }

    fn event(&mut self, event: &Event, _: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        let forbidden = event.changes.iter().any(|change| {
            change
                .delta
                .as_ref()
                .and_then(|delta| delta.new.as_deref())
                .and_then(|text| Doc::parse(text).ok())
                .and_then(|doc| rdm_kernel::query::scalar(&doc, "title").ok().flatten())
                .as_deref()
                == Some("forbidden")
        });
        Ok(if forbidden {
            Verdict::Refuse(vec![Reason {
                doc: None,
                message: "a note may not be titled `forbidden`".to_string(),
            }])
        } else {
            Verdict::Accept
        })
    }
}

/// An extension of one page, `GET <path>`, that says its name.
pub struct OnePage {
    /// The extension's name.
    pub name: &'static str,
    /// The page's path, below the mount.
    pub path: &'static str,
}

impl Extension for OnePage {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let op = format!("{}.page", self.name);
        Ok(Manifest {
            operations: vec![page_operation(&op, false)],
            routes: vec![RouteSpec::new(RouteMethod::Get, self.path, op)],
            ..manifest(self.name)
        })
    }

    fn call(&mut self, _: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Ok(json!(RouteResponse::new(200).body(
            "text/html; charset=utf-8",
            format!("<h1>{}</h1>", self.name)
        )))
    }
}

/// How long a parked call, or a test waiting for one, waits before it fails.
pub const WATCHDOG: Duration = Duration::from_secs(60);

/// Where the calls of [`Gate`] stop: each waits until the test opens the
/// latch, which then closes behind them for the next ones.
#[derive(Default)]
pub struct Latch {
    /// How many calls wait, and how often the latch was opened.
    state: Mutex<(usize, usize)>,
    changed: Condvar,
}

impl Latch {
    /// Waits until the latch is next opened.
    pub fn park(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 += 1;
        self.changed.notify_all();
        let opened = state.1;
        let (_state, waited) = self
            .changed
            .wait_timeout_while(state, WATCHDOG, |state| state.1 == opened)
            .unwrap();
        assert!(!waited.timed_out(), "the test never opened the latch");
    }

    /// Waits until `calls` calls wait at the latch.
    pub async fn parked(self: &Arc<Self>, calls: usize) {
        let latch = self.clone();
        tokio::task::spawn_blocking(move || {
            let state = latch.state.lock().unwrap();
            let (_state, waited) = latch
                .changed
                .wait_timeout_while(state, WATCHDOG, |state| state.0 < calls)
                .unwrap();
            assert!(!waited.timed_out(), "{calls} calls never came to wait");
        })
        .await
        .unwrap();
    }

    /// Lets every waiting call go on.
    pub fn open(&self) {
        let mut state = self.state.lock().unwrap();
        *state = (0, state.1 + 1);
        self.changed.notify_all();
    }
}

/// The `gate` extension, whose operations stop at its latch.
///
/// - `gate.put-then-fail` stages a note, stops, and then fails.
/// - `gate.update` reads a note, stops, and then adds a line to its body.
/// - `gate.put-then-edges` stages a note that follows another, reads the
///   project's edges, stops, and then returns the edges it read.
pub struct Gate(pub Arc<Latch>);

impl Extension for Gate {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let string = || json!({ "type": "string" });
        let note = json!({
            "project": string(), "slug": string(), "line": string(), "follows": string(),
        });
        let required = &["project", "slug"];
        Ok(Manifest {
            operations: vec![
                operation("gate.put-then-fail", true, note.clone(), required),
                operation("gate.update", true, note.clone(), required),
                operation("gate.put-then-edges", true, note, required),
            ],
            ..manifest("gate")
        })
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        let (project, slug) = (text(&input, "project"), text(&input, "slug"));
        if op == "gate.put-then-fail" {
            let doc = document(&[("title", slug), ("status", "open")], "")?;
            host.put(project, &DocRef::new("note", slug), &doc)?;
            self.0.park();
            return Err(invalid("it fails after it wrote"));
        }
        if op == "gate.put-then-edges" {
            let fields = [
                ("title", slug),
                ("status", "open"),
                ("follows", text(&input, "follows")),
            ];
            let doc = document(&fields, "")?;
            host.put(project, &DocRef::new("note", slug), &doc)?;
            let edges = host.call("edge.list", json!({ "project": project }))?;
            self.0.park();
            return Ok(edges);
        }
        let before = show(project, slug, host)?;
        self.0.park();
        let fields = [
            ("title", text(&before, "title")),
            ("status", text(&before, "status")),
        ];
        let body = format!("{}{}\n", text(&before, "body"), text(&input, "line"));
        let doc = document(&fields, &body)?;
        host.put(project, &DocRef::new("note", slug), &doc)?;
        Ok(json!({ "was": before["body"] }))
    }
}
