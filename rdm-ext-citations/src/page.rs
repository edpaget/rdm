//! The page of a tour: what `tour.page` answers
//! `GET /projects/{project}/tour` with.
//!
//! The answer in JSON is the document `tour.show` returns. The HTML is only
//! the content of the page; the server puts it in its layout. Nothing of the
//! source repository is in it unescaped ([`visible`], and the template's own
//! escaping).

use std::collections::HashMap;

use askama::Template;
use rdm_extkit::text::visible;
use rdm_host::http::{Pages, RouteMethod, RouteRequest, RouteResponse, RouteSpec};
use rdm_host::{ErrorClass, ExtensionError};
use rdm_kernel::kind::DocRef;
use rdm_kernel::link::{CodeFragment, Link as SourceLink};

use crate::KIT;
use crate::diff::Side;
use crate::outline::LineRange;
use crate::present::{
    self, Changed, OwnText, Row, Source, covers, item_lines, numbered, place, rows_width, section,
    section_ref, sign, status, text_side, width, without_blank,
};
use crate::range::Asked;
use crate::room::{LIST, Room};
use crate::tour_json::{CodeJson, RunJson, Status, StopJson, TourJson};

/// The operation of the route.
pub(crate) const OPERATION: &str = "tour.page";

/// The page's route, in the navigation of every page of a project.
pub(crate) fn route() -> RouteSpec {
    RouteSpec::new(RouteMethod::Get, "/projects/{project}/tour", OPERATION)
        .titled("Tour")
        .produces(&["text/html", "application/json"])
}

/// What `request` asks for: the project, and the range unless it asks for
/// nothing but the form.
pub(crate) fn asked(
    request: &RouteRequest,
) -> std::result::Result<(String, Option<Asked>), ExtensionError> {
    let project = request
        .params
        .get("project")
        .cloned()
        .ok_or_else(|| KIT.invalid_input("the request names no project"))?;
    let given = |name: &str| {
        let mut query = request.query.iter();
        query.find(|(key, _)| key == name).map(|(_, value)| value)
    };
    let (base, head) = (given("base"), given("head"));
    if is_html(request) && base.is_none() && head.is_none() {
        return Ok((project, None));
    }
    let revision = |given: Option<&String>| {
        let given = given.map(|rev| rev.trim()).filter(|rev| !rev.is_empty());
        given.map(str::to_string)
    };
    let asked = Asked {
        base: revision(base),
        head: revision(head),
        on: None,
    };
    Ok((project, Some(asked)))
}

/// The answer to `request`: `tour`, which is of `asked`, or the form alone
/// when it asks for none.
///
/// # Errors
///
/// The error of the tour, unless the reader of the form can do something
/// about it: then the form has the message.
pub(crate) fn answer(
    request: &RouteRequest,
    project: &str,
    asked: Option<Asked>,
    tour: Option<std::result::Result<TourJson, ExtensionError>>,
) -> std::result::Result<RouteResponse, ExtensionError> {
    let (tour, refusal) = match tour {
        None => (None, None),
        Some(Ok(tour)) => (Some(tour), None),
        Some(Err(err)) if is_html(request) && is_of_the_range(&err) => (None, Some(err)),
        Some(Err(err)) => return Err(err),
    };
    if let (false, Some(tour)) = (is_html(request), &tour) {
        let json = serde_json::to_string(tour)
            .map_err(|err| KIT.internal("unwritable-output", err.to_string()))?;
        return Ok(RouteResponse::new(200).body("application/json", json));
    }
    let status = match refusal.as_ref().map(|err| err.class) {
        None => 200,
        Some(ErrorClass::NotFound) => 404,
        Some(ErrorClass::InvalidInput) => 400,
        Some(_) => 409,
    };
    let Asked { base, head, .. } = asked.unwrap_or_default();
    // The tour is gone before the page is written: each holds every name.
    let tour = tour.map(|tour| {
        let links = Links {
            pages: &request.pages,
            project,
            base: &tour.base,
            head: &tour.head,
        };
        Shown::new(&tour, &links)
    });
    let page = Page {
        action: &request.path,
        base: base.unwrap_or_default(),
        head: head.unwrap_or_default(),
        refusal: refusal.map(|err| visible(&err.message).into_owned()),
        tour,
    };
    let html = page
        .render()
        .map_err(|err| KIT.internal("render", err.to_string()))?;
    Ok(RouteResponse::new(status).body("text/html; charset=utf-8", html))
}

fn is_html(request: &RouteRequest) -> bool {
    request.media_type == "text/html"
}

/// Whether another range, or a source repository, would do away with `err`.
fn is_of_the_range(err: &ExtensionError) -> bool {
    [
        "citations.no-source-repo",
        "citations.revision-missing",
        "citations.revision-unreachable",
        "citations.no-default-branch",
        "citations.no-common-base",
        "citations.invalid-change-revision-input",
    ]
    .contains(&err.code.as_str())
}

/// The page's content.
#[derive(Template)]
#[template(path = "tour.html")]
struct Page<'t> {
    action: &'t str,
    base: String,
    head: String,
    refusal: Option<String>,
    tour: Option<Shown>,
}

/// Text that leads somewhere when there is a page for it.
struct Link {
    text: String,
    href: Option<String>,
}

struct Shown {
    base: String,
    head: String,
    documents: String,
    note: Option<String>,
    links_note: Option<String>,
    summary: String,
    stops: Vec<Stop>,
    unexplained: Vec<Unexplained>,
    lists: Vec<(&'static str, Vec<(Link, String)>)>,
    omitted: Vec<String>,
}

struct Stop {
    id: String,
    name: Link,
    title: String,
    status: &'static str,
    /// The section's own text, when it is shown as a whole.
    text: Option<String>,
    subsections: String,
    /// What there is to say of its text, or of `rows`.
    said: Vec<String>,
    /// Its changed lines and what is around them.
    rows: Block,
    code: Vec<Code>,
    /// `None` when they could not be read.
    linked_from: Option<Vec<Link>>,
}

struct Code {
    place: Link,
    covers: String,
    at_head: &'static str,
    citations: Vec<(Link, String)>,
    /// What stands above `changes`.
    above: Option<&'static str>,
    changes: Block,
    shown_at: Option<Link>,
    narrower: u32,
}

struct Unexplained {
    item: Link,
    changes: Block,
}

/// Changed lines, or those of a section with some, as one piece of
/// preformatted text.
struct Block {
    runs: Vec<Lines>,
    blank: Vec<Link>,
}

impl Block {
    fn is_empty(&self) -> bool {
        self.runs.is_empty() && self.blank.is_empty()
    }
}

/// Consecutive changed lines, an unchanged one, or what stands for those left
/// out.
struct Lines {
    /// What says which item they are in.
    item: Option<String>,
    /// The space before the first line's number.
    pad: String,
    /// The first line's number, or the range when the lines are not shown.
    first: Link,
    /// What follows it, up to the end of the last line.
    rest: String,
}

/// The pages the parts of one tour are linked to.
struct Links<'t> {
    pages: &'t Pages,
    project: &'t str,
    base: &'t str,
    head: &'t str,
}

impl Links<'_> {
    fn source(&self, source: &Source<'_>) -> Option<String> {
        // A name that is not UTF-8 is listed with this in it, and is not found
        // by what it reads as.
        if source.path.contains(char::REPLACEMENT_CHARACTER) {
            return None;
        }
        let rev = match source.side {
            Side::Base => self.base,
            Side::Head => self.head,
        };
        let fragment = source.lines.map(|LineRange { start, end }| {
            CodeFragment::Lines(start, Some(end).filter(|end| *end != start))
        });
        let link = SourceLink::Code {
            path: source.path.to_string(),
            rev: Some(rev.to_string()),
            fragment,
        };
        self.pages.source(self.project, &link.to_string())
    }

    fn lines(&self, text: String, path: &str, side: Side, lines: LineRange) -> Link {
        let lines = Some(lines);
        let href = self.source(&Source { path, side, lines });
        Link { text, href }
    }

    /// `runs` of the file at `path`.
    fn block<'r>(&self, path: &str, runs: impl IntoIterator<Item = &'r RunJson>) -> Block {
        let (runs, blank) = without_blank(runs);
        let width = width(runs.iter().map(|run| run.end));
        let items = item_lines(&runs);
        let runs = runs
            .into_iter()
            .zip(items)
            .map(|(run, item)| Lines {
                item,
                ..self.run_lines(path, run, width)
            })
            .collect();
        let blank = blank.into_iter().map(|run| self.run(place(run), path, run));
        Block {
            runs,
            blank: blank.collect(),
        }
    }

    /// `text`, which leads to `run` of the file at `path`.
    fn run(&self, text: String, path: &str, run: &RunJson) -> Link {
        let RunJson { start, end, .. } = *run;
        self.lines(text, path, run.side, LineRange { start, end })
    }

    /// `run` of the file at `path`, its numbers in a column of `width`.
    fn run_lines(&self, path: &str, run: &RunJson, width: usize) -> Lines {
        let (first, mut rest) = match numbered(run) {
            None => (place(run), "  (too much to show)".to_string()),
            Some(mut lines) => {
                let sign = sign(run.side);
                let first = lines.next().map(|(_, line)| format!("  {line}"));
                let mut rest = first.unwrap_or_default();
                for (number, line) in lines {
                    let number = format!("{sign}{number}");
                    rest += &format!("\n{number:>width$}  {line}");
                }
                (format!("{sign}{}", run.start), rest)
            }
        };
        if run.no_newline {
            rest += &format!("\n{:width$}  (no line feed at the end)", "");
        }
        Lines {
            item: None,
            pad: " ".repeat(width.saturating_sub(first.len())),
            first: self.run(first, path, run),
            rest,
        }
    }

    /// `rows` of the document at `path`. Only changed lines have a link.
    fn rows(&self, path: &str, rows: &[Row<'_>]) -> Block {
        let width = rows_width(rows);
        let plain = |first: String, rest: String| Lines {
            item: None,
            pad: " ".repeat(width.saturating_sub(first.chars().count())),
            first: Link {
                text: first,
                href: None,
            },
            rest,
        };
        let runs = rows.iter().map(|row| match row {
            Row::Run(run) => self.run_lines(path, run, width),
            Row::Unchanged(number, line) => plain(number.to_string(), format!("  {line}")),
            Row::LeftOut => plain("…".to_string(), String::new()),
        });
        Block {
            runs: runs.collect(),
            blank: Vec::new(),
        }
    }
}

impl Shown {
    fn new(tour: &TourJson, links: &Links<'_>) -> Shown {
        let ids: HashMap<(&str, Option<&str>), String> = tour
            .stops
            .iter()
            .enumerate()
            .map(|(at, stop)| {
                let name = (stop.document.as_str(), stop.heading.as_deref());
                (name, format!("stop-{}", at + 1))
            })
            .collect();
        let changed = Changed::new(tour);
        let stops = tour
            .stops
            .iter()
            .enumerate()
            .map(|(at, stop)| Stop::new(at, stop, changed.own_text(stop), &ids, links))
            .collect();

        let mut unexplained = Vec::new();
        for file in &tour.not_explained.code {
            for found in changed.items(file) {
                let text = present::unexplained(&file.path, &found);
                let item = match found.item {
                    Some(item) => links.lines(text, &file.path, found.side, item.lines),
                    None => Link { text, href: None },
                };
                unexplained.push(Unexplained {
                    item,
                    changes: links.block(&file.path, found.runs),
                });
            }
        }
        let lists = present::lists(&tour.not_explained).into_iter();
        let lists = lists.map(|(title, items)| {
            // Not every entry of a list is a link.
            let mut room = Room::new(LIST);
            let items = items
                .into_iter()
                .map(|item| {
                    let href = item.source.and_then(|source| links.source(&source));
                    let href = href.filter(|href| room.take(href.len()));
                    let text = item.label;
                    (Link { text, href }, item.rest)
                })
                .collect();
            (title, items)
        });
        let note = |note: &Option<String>| note.as_deref().map(|note| visible(note).into_owned());
        Shown {
            base: tour.base.clone(),
            head: tour.head.clone(),
            documents: visible(&tour.documents).into_owned(),
            note: note(&tour.note),
            links_note: note(&tour.links_note),
            summary: present::summary(tour),
            stops,
            unexplained,
            lists: lists.collect(),
            omitted: present::omitted(&tour.omitted)
                .into_iter()
                .map(|(_, said)| said)
                .collect(),
        }
    }
}

impl Stop {
    fn new(
        at: usize,
        stop: &StopJson,
        own_text: OwnText<'_>,
        ids: &HashMap<(&str, Option<&str>), String>,
        links: &Links<'_>,
    ) -> Stop {
        let name = section(&stop.document, stop.heading.as_deref());
        let OwnText { whole, said, rows } = own_text;
        let document = |label: &str| {
            let (kind, id) = label.split_once('/')?;
            let doc = DocRef::new(kind, id);
            Some(links.pages.document(links.project, &doc))
        };
        Stop {
            id: format!("stop-{}", at + 1),
            name: match stop.status {
                // The section may not be there to be led to.
                Status::NotRead => Link {
                    text: name,
                    href: None,
                },
                _ => links.lines(name, &stop.document, text_side(stop), stop.lines),
            },
            title: visible(stop.title.as_deref().unwrap_or_default()).into_owned(),
            status: status(stop.status),
            text: whole,
            subsections: present::subsections(stop),
            said,
            rows: links.rows(&stop.document, &rows),
            code: stop
                .code
                .iter()
                .map(|code| Code::new(code, ids, links))
                .collect(),
            linked_from: stop.linked_from.as_ref().map(|from| {
                from.iter()
                    .map(|from| Link {
                        text: present::linking(from),
                        href: document(&from.document),
                    })
                    .collect()
            }),
        }
    }
}

impl Code {
    fn new(
        code: &CodeJson,
        ids: &HashMap<(&str, Option<&str>), String>,
        links: &Links<'_>,
    ) -> Code {
        let CodeJson { path, side, .. } = code;
        let citations = code
            .citations
            .iter()
            .map(|citation| {
                let line = LineRange {
                    start: citation.line,
                    end: citation.line,
                };
                let name = format!("Line {}", citation.line);
                (
                    links.lines(name, path, *side, line),
                    present::said(&citation.text),
                )
            })
            .collect();
        Code {
            place: links.lines(visible(path).into_owned(), path, *side, code.covers.lines),
            covers: covers(&code.covers),
            at_head: present::at_head(code.at_head),
            citations,
            above: (!code.changes.is_empty()).then(|| present::above_changes(&code.covers)),
            changes: links.block(path, &code.changes),
            shown_at: code.shown_at.as_ref().map(|at| {
                let id = ids.get(&(at.document.as_str(), at.heading.as_deref()));
                Link {
                    text: section_ref(at),
                    href: id.map(|id| format!("#{id}")),
                }
            }),
            narrower: code.narrower_lines,
        }
    }
}
