//! `rdm-measure task-page`: how long `rdm serve` takes to answer a task page.
//!
//! [`measure`] seeds a temporary git plan repo with tasks, a given number of
//! them linking to one task, commits it, and requests that task's page from
//! the `rdm` binary it is given, over one connection. Each representation
//! gets a server of its own, so its first request finds nothing the other
//! left behind. The figures are the caller's wall-clock time from sending a
//! request to having the whole body.
//!
//! Nothing of the caller's is read: the plan repo, `HOME` and the `XDG_*`
//! directories the server sees are in the temporary directory, which is
//! deleted when the measurement ends.

use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use rdm_ext_tasks::ops::{CreateTask, create_task};
use rdm_kernel::Store;
use rdm_store_git::GitStore;
use serde_json::Value;

/// How long after the last write the server is started. The filesystem store
/// tells a file written less than two seconds ago apart by its content, not
/// its metadata, which is not what a server that has been up for a while
/// does.
const SETTLE: Duration = Duration::from_secs(3);

/// How long the server may take to listen, or to answer one request.
const PATIENCE: Duration = Duration::from_secs(60);

/// The project the tasks are in.
const PROJECT: &str = "measured";

/// The task whose page is requested.
const TARGET: &str = "target";

/// What to measure.
#[derive(Debug, Clone)]
pub struct Options {
    /// The `rdm` binary whose `serve` is measured.
    pub rdm_bin: PathBuf,
    /// How many tasks the project has, the requested one included.
    pub tasks: usize,
    /// How many of the others link to it; the rest link to one another.
    pub backlinks: usize,
    /// How many requests are made in each representation, the first included.
    pub requests: usize,
}

/// How long the requests of one representation took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timings {
    /// The first request of the server.
    pub first: Duration,
    /// The median of the later ones.
    pub median: Duration,
    /// The 90th percentile of the later ones (nearest rank).
    pub p90: Duration,
}

/// One measurement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// How many tasks the project had.
    pub tasks: usize,
    /// How many documents each page listed as referring to the task.
    pub backlinks: usize,
    /// How many requests were made in each representation.
    pub requests: usize,
    /// The page as HTML.
    pub html: Timings,
    /// The page as HAL.
    pub hal: Timings,
}

impl Report {
    /// The report as text, one line per representation.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = format!(
            "{} tasks, {} backlinks, {} requests\n",
            self.tasks, self.backlinks, self.requests
        );
        for (name, times) in [("HTML", &self.html), ("HAL", &self.hal)] {
            let ms = |time: Duration| time.as_secs_f64() * 1000.0;
            let _ = writeln!(
                out,
                "{name:<5} first {:8.1} ms   median {:8.1} ms   p90 {:8.1} ms",
                ms(times.first),
                ms(times.median),
                ms(times.p90)
            );
        }
        out
    }
}

/// Runs the measurement `options` describes.
///
/// # Errors
///
/// A message when the options ask for fewer than two requests or for more
/// backlinks than there are other tasks, when the plan repo cannot be
/// written, when the server does not start or answer, or when a page does
/// not list exactly the backlinks that were written.
pub fn measure(options: &Options) -> Result<Report, String> {
    if options.requests < 2 {
        return Err("--requests must be at least 2: the first is reported apart".to_string());
    }
    if options.tasks <= options.backlinks {
        return Err("--tasks must be more than --backlinks: the task itself is one".to_string());
    }
    let dir = tempfile::tempdir().map_err(|e| format!("no temporary directory: {e}"))?;
    let plans = dir.path().join("plans");
    seed(&plans, options).map_err(|e| format!("could not write the plan repo: {e}"))?;
    std::thread::sleep(SETTLE);

    let requested = |accept, listed: fn(&str) -> Option<usize>| {
        let server = Server::start(&options.rdm_bin, dir.path(), &plans)?;
        let mut client = Client::connect(&server.address)
            .map_err(|e| format!("could not connect to {}: {e}", server.address))?;
        let mut times = Vec::with_capacity(options.requests);
        for _ in 0..options.requests {
            let started = Instant::now();
            let page = client
                .get(&format!("/projects/{PROJECT}/tasks/{TARGET}"), accept)
                .map_err(|e| format!("the page was not answered: {e}"))?;
            times.push(started.elapsed());
            let found = listed(&page);
            if found != Some(options.backlinks) {
                return Err(format!(
                    "the {accept} page lists {found:?} backlinks, not {}",
                    options.backlinks
                ));
            }
        }
        Ok(timings(times[0], &mut times[1..]))
    };
    Ok(Report {
        tasks: options.tasks,
        backlinks: options.backlinks,
        requests: options.requests,
        html: requested("text/html", listed_in_html)?,
        hal: requested("application/hal+json", listed_in_hal)?,
    })
}

/// The timings of a server's `first` request and its `later` ones, of which
/// there is at least one.
fn timings(first: Duration, later: &mut [Duration]) -> Timings {
    later.sort_unstable();
    Timings {
        first,
        median: percentile(later, 50),
        p90: percentile(later, 90),
    }
}

/// The nearest-rank `percent`th percentile of `sorted`, which holds at least
/// one time.
pub(super) fn percentile(sorted: &[Duration], percent: usize) -> Duration {
    sorted[(sorted.len() * percent).div_ceil(100).max(1) - 1]
}

/// How many entries the "Referenced by" list of an HTML page has.
fn listed_in_html(page: &str) -> Option<usize> {
    let (_, section) = page.split_once("id=\"referenced-by\"")?;
    let (section, _) = section.split_once("</section>")?;
    Some(section.matches("<li>").count())
}

/// How many `rdm:backlink` links a HAL page has.
fn listed_in_hal(page: &str) -> Option<usize> {
    let page: Value = serde_json::from_str(page).ok()?;
    match &page["_links"]["rdm:backlink"] {
        Value::Array(links) => Some(links.len()),
        Value::Object(_) => Some(1),
        _ => None,
    }
}

/// Writes and commits a plan repo at `root` with one project of
/// `options.tasks` tasks of about 870 bytes, each with one body link.
fn seed(root: &Path, options: &Options) -> rdm_core::error::Result<()> {
    let mut store = GitStore::init(root)?.with_kinds(crate::kinds());
    rdm_core::ops::init::init(&mut store)?;
    rdm_core::ops::project::create_project(&mut store, PROJECT, PROJECT)?;
    let others = options.tasks - 1;
    let name = |i: usize| format!("task-{i:05}");
    for i in 0..options.tasks {
        // The last is the requested task; each of the others links to it, or
        // to the next of them.
        let (slug, link) = if i == others {
            (TARGET.to_string(), name(0))
        } else if i < options.backlinks {
            (name(i), TARGET.to_string())
        } else {
            (name(i), name((i + 1) % others))
        };
        let mut body = format!("See [the other](rdm:task/{link}).\n\n");
        while body.len() < 750 {
            body.push_str("Nothing in this line refers to anything; it is here for its length.\n");
        }
        let title = format!("Task {i}");
        create_task(
            &mut store,
            CreateTask {
                body: Some(&body),
                project: PROJECT,
                slug: &slug,
                title: &title,
                ..Default::default()
            },
        )
        .map_err(|e| rdm_core::error::Error::Io(io::Error::other(e.to_string())))?;
    }
    store.commit()?;
    store.commit_whole_tree("measured")?;
    Ok(())
}

/// A running `rdm serve`, stopped and reaped when dropped.
struct Server {
    child: Child,
    /// `host:port`.
    address: String,
}

impl Server {
    /// Starts `rdm_bin` over the plan repo `plans`, with the other
    /// directories it could read below `home`.
    fn start(rdm_bin: &Path, home: &Path, plans: &Path) -> Result<Server, String> {
        let mut child = Command::new(rdm_bin)
            .args(["serve", "--port", "0"])
            .env_clear()
            .envs(std::env::var_os("PATH").map(|path| ("PATH", path)))
            .env("RDM_ROOT", plans)
            .env("RDM_SESSION", "measured")
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .current_dir(home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not start {}: {e}", rdm_bin.display()))?;
        let stderr = child.stderr.take();
        let mut server = Server {
            child,
            address: String::new(),
        };
        let (told, tell) = mpsc::channel();
        std::thread::spawn(move || {
            // Read to the end, so the server never waits to write.
            for line in stderr.into_iter().flat_map(|s| BufReader::new(s).lines()) {
                let Ok(line) = line else { return };
                let _ = told.send(line);
            }
        });
        let mut said = String::new();
        let deadline = Instant::now() + PATIENCE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(line) = tell.recv_timeout(left) else {
                return Err(format!("the server never said it is listening: {said}"));
            };
            if let Some((_, address)) = line.split_once("listening on http://") {
                server.address = address.trim().to_string();
                return Ok(server);
            }
            said.push_str(&line);
            said.push('\n');
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One connection to the server, kept for every request.
struct Client {
    stream: BufReader<TcpStream>,
    address: String,
}

impl Client {
    fn connect(address: &str) -> io::Result<Client> {
        let stream = TcpStream::connect(address)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(PATIENCE))?;
        Ok(Client {
            stream: BufReader::new(stream),
            address: address.to_string(),
        })
    }

    /// The body `path` is answered with, which must be a 200 that states its
    /// length.
    fn get(&mut self, path: &str, accept: &str) -> io::Result<String> {
        let address = &self.address;
        let request = format!("GET {path} HTTP/1.1\r\nHost: {address}\r\nAccept: {accept}\r\n\r\n");
        self.stream.get_mut().write_all(request.as_bytes())?;
        let mut line = String::new();
        self.stream.read_line(&mut line)?;
        let status = line.trim().to_string();
        let mut length = None;
        loop {
            line.clear();
            if self.stream.read_line(&mut line)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let Some((name, value)) = line.trim().split_once(':') else {
                break;
            };
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
        let length = length.ok_or_else(|| io::Error::other(format!("no length: {status}")))?;
        let mut body = vec![0; length];
        self.stream.read_exact(&mut body)?;
        let body = String::from_utf8(body).map_err(io::Error::other)?;
        if !status.contains(" 200 ") {
            return Err(io::Error::other(format!("{status}: {body}")));
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_request_is_apart_and_ranks_are_of_the_rest() {
        let ms = Duration::from_millis;
        let mut later: Vec<Duration> = (1..=10).rev().map(ms).collect();
        let times = timings(ms(99), &mut later);
        assert_eq!(
            (times.first, times.median, times.p90),
            (ms(99), ms(5), ms(9))
        );
        assert_eq!(timings(ms(1), &mut [ms(7)]).p90, ms(7));
    }
}
