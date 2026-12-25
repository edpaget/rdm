//! How much memory `rdm` takes for a tour of a change that is made to take
//! much, as text, as JSON and as the page of a server: the most any one of the
//! processes had resident, which the operating system knows.
//!
//! What it measures and what not: the whole process, its allocator and what
//! that keeps of freed memory, and a `git` it waits for instead when that had
//! more; not what is swapped out or compressed. No other process counts, so
//! other tests do not disturb it. On Linux a child starts with the number its
//! parent had, so this process holds no output: it reads each line by line.

#![cfg(unix)]

use std::io::{BufRead, BufReader, BufWriter, Write};
use std::net::TcpStream;
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Child, ExitStatus, Stdio};

#[path = "common/sandbox.rs"]
mod sandbox;
#[path = "support/source_repos.rs"]
mod source_repos;
use sandbox::git_test_support::git_command;
use source_repos::Repos;

const MB: u64 = 1_000_000;

/// A process whose memory is asked for at its end. It is killed when dropped
/// before that.
struct Measured {
    child: Child,
    ended: bool,
}

impl Measured {
    fn new(child: Child) -> Measured {
        let ended = false;
        Measured { child, ended }
    }

    /// Waits for its end: how it ended, and the most memory it had resident,
    /// in bytes.
    fn end(mut self) -> (ExitStatus, u64) {
        let pid = libc::pid_t::try_from(self.child.id()).unwrap();
        let mut status = 0;
        // SAFETY: `rusage` is a C struct of integers alone, and every one of
        // them can be zero.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        // SAFETY: both pointers are to live variables of the types `wait4`
        // writes. `pid` is a child of this process that was not waited for: only
        // this method and `drop` do so, and this one takes the value and sets
        // `ended`, so the number cannot be another process's by now.
        let waited = unsafe { libc::wait4(pid, &raw mut status, 0, &raw mut usage) };
        assert_eq!(waited, pid, "{}", std::io::Error::last_os_error());
        self.ended = true;
        let most = u64::try_from(usage.ru_maxrss).unwrap();
        // macOS counts bytes, Linux KiB.
        let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
        (ExitStatus::from_raw(status), most * unit)
    }
}

impl Drop for Measured {
    fn drop(&mut self) {
        if !self.ended {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Output {
    Text,
    Json,
    Page,
}

const OUTPUTS: [Output; 3] = [Output::Text, Output::Json, Output::Page];

/// The most memory `rdm` had when it made the tour of the branches `before`
/// to `after` as `output`, after giving `each` line of that.
fn peak(repos: &Repos, output: Output, mut each: impl FnMut(&str)) -> u64 {
    let format = match output {
        Output::Text => "human",
        Output::Json => "json",
        Output::Page => return peak_of_server(repos, each),
    };
    let args = repos.args(&["--base", "before", "--head", "after"], format);
    let mut command = repos.command_in(repos.config.path(), &args);
    let child = command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn();
    let mut running = Measured::new(child.unwrap());
    let stdout = running.child.stdout.take().unwrap();
    each_line(BufReader::new(stdout), &mut each);
    let (status, most) = running.end();
    assert!(status.success(), "{output:?}: {status}");
    most
}

/// [`peak`] for the page.
fn peak_of_server(repos: &Repos, mut each: impl FnMut(&str)) -> u64 {
    let mut command = repos.command_in(repos.config.path(), &["serve", "--port", "0"]);
    let command = command.stdin(Stdio::null()).stdout(Stdio::null());
    let child = command.stderr(Stdio::piped()).spawn();
    let mut running = Measured::new(child.unwrap());
    let mut stderr = BufReader::new(running.child.stderr.take().unwrap());
    let address = loop {
        let mut line = String::new();
        let read = stderr.read_line(&mut line).unwrap();
        assert!(read > 0, "rdm serve exited before listening");
        if let Some((_, address)) = line.trim().split_once("listening on http://") {
            break address.to_string();
        }
    };
    // So that it never waits for a full pipe. It ends with the server.
    let drained = std::thread::spawn(move || std::io::copy(&mut stderr, &mut std::io::sink()));

    let mut stream = TcpStream::connect(&address).unwrap();
    write!(
        stream,
        "GET /x/citations/projects/demo/tour?base=before&head=after HTTP/1.1\r\nHost: {address}\r\n\
         Accept: text/html\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = BufReader::new(stream);
    let mut status = String::new();
    answer.read_line(&mut status).unwrap();
    assert!(status.starts_with("HTTP/1.1 200 "), "{status}");
    each_line(answer, &mut each);

    running.child.kill().unwrap();
    let (_, most) = running.end();
    drained.join().unwrap().unwrap();
    most
}

fn each_line(mut from: impl BufRead, each: &mut impl FnMut(&str)) {
    let mut line = Vec::new();
    while from.read_until(b'\n', &mut line).unwrap() > 0 {
        each(&String::from_utf8_lossy(&line));
        line.clear();
    }
}

/// The number `line` has directly after `before`, if it has that.
fn number_after(line: &str, before: &str) -> Option<u32> {
    let (_, rest) = line.split_once(before)?;
    let end = rest.find(|c: char| !c.is_ascii_digit());
    rest[..end.unwrap_or(rest.len())].parse().ok()
}

/// Adds the branches `before` and `after`, a commit on it, to the source of
/// `repos`. `was` and `is` write what each of the two changes, as `git
/// fast-import` takes it.
fn import(repos: &Repos, was: impl Fn(&mut dyn Write), is: impl Fn(&mut dyn Write)) {
    let mut command = git_command();
    let command = command.args(["fast-import", "--quiet"]);
    let command = command.current_dir(&repos.source).stdin(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let mut to = BufWriter::new(child.stdin.take().unwrap());
    let who = "committer test <test@test.com> 1700000000 +0000\ndata 0";
    writeln!(to, "commit refs/heads/before\n{who}").unwrap();
    was(&mut to);
    writeln!(to, "commit refs/heads/after\n{who}\nfrom refs/heads/before").unwrap();
    is(&mut to);
    to.into_inner().unwrap().flush().unwrap();
    assert!(child.wait().unwrap().success());
}

/// The file at `path` with `content`, for [`import`].
fn file(to: &mut dyn Write, path: &str, content: &str) {
    let length = content.len();
    writeln!(to, "M 100644 inline {path}\ndata {length}\n{content}").unwrap();
}

#[test]
fn a_tour_over_moved_files_with_long_paths_takes_under_half_a_gigabyte() {
    let count = 20_000;
    let repos = Repos::new("tour", &[("a.rs", "fn a() {}\n")]);
    // `rdm` reads every directory of a path again for each file, so there are
    // few of them and none has more than two hundred entries.
    let path = |n: u32| {
        let name = format!("/{:03}/f{n:06}.rs", n / 100);
        let length = 3_800 - "from".len() - name.len();
        let mut deep = format!("/{}", "d".repeat(999)).repeat(length / 1_000 + 1);
        deep.truncate(length);
        format!("from{deep}{name}")
    };
    assert_eq!((path(0).len(), path(count - 1).len()), (3_800, 3_800));
    let was = |to: &mut dyn Write| {
        for n in 0..count {
            file(to, &path(n), &format!("// {n}\n"));
        }
    };
    import(&repos, was, |to| writeln!(to, "R from into").unwrap());
    let measure = |output| {
        let (mut listed, mut left_out) = (0, 0);
        // The JSON has the number before the list it is of.
        let mut number = 0;
        let most = peak(&repos, output, |line| match output {
            Output::Json => {
                listed += u32::from(line.contains("\"change\": \"moved\""));
                number = number_after(line, "\"count\": ").unwrap_or(number);
                if line.contains("\"list\": \"whole_files\"") {
                    left_out += number;
                }
            }
            Output::Text | Output::Page => {
                listed += u32::from(line.contains(": moved, unchanged, from "));
                let said = "Too many files changed as a whole to list them all: ";
                left_out += number_after(line, said).unwrap_or(0);
            }
        });
        eprintln!("{output:?}: {} MB", most / MB);
        assert!(most < 500 * MB, "{output:?}: {} MB", most / MB);
        assert!(listed > 0 && left_out > 0, "{output:?}: {listed}");
        assert_eq!(listed + left_out, count, "{output:?}");
    };
    std::thread::scope(|scope| {
        for output in OUTPUTS {
            scope.spawn(move || measure(output));
        }
    });
}

#[test]
fn a_tour_over_documents_of_headings_alone_takes_under_a_gigabyte() {
    // The few come first: without a limit they take over 1.1 GB, and all of
    // them so much that the machine may not have it.
    for count in [6, 40] {
        let repos = Repos::new("tour", &[("a.rs", "fn a() {}\n")]);
        // Of both kinds of heading. What may follow an underline is easily
        // missed by whatever judges a document before it is parsed.
        let headings = ["# a\n", "a\n=\x0b\n"].map(|one| one.repeat(1024 * 1024 / one.len() - 2));
        let documents = |to: &mut dyn Write, end: &str| {
            for (n, headings) in (0..count).zip(headings.iter().cycle()) {
                file(to, &format!("docs/{n:02}.md"), &format!("{headings}{end}"));
            }
        };
        import(&repos, |to| documents(to, ""), |to| documents(to, "one\n"));
        for output in OUTPUTS {
            let (mut named, mut left_out) = (0, None);
            let most = peak(&repos, output, |line| {
                let (name, number) = match output {
                    Output::Json => ("\"reason\": \"too-many-headings\"", "\"documents\": "),
                    Output::Text | Output::Page => (
                        ": no room for its headings: 1 changed line",
                        "Too many headings to hold: ",
                    ),
                };
                named += u32::from(line.contains(name));
                left_out = number_after(line, number).or(left_out);
            });
            eprintln!("{count} documents, {output:?}: {} MB", most / MB);
            assert!(most < 1_000 * MB, "{output:?}: {} MB", most / MB);
            assert_eq!((named, left_out), (count, Some(count)), "{output:?}");
        }
    }
}
