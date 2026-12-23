//! One running child: its pipes, the threads that keep them from blocking
//! the host, and the wait loop that answers its `host/*` requests until the
//! response arrives or the deadline passes.

use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::extension::{Fault, Warning};
use crate::host_api::Host;
use crate::protocol::host_side::answer;
use crate::protocol::{Message, RpcError, decode_line, encode_line};

/// How long a child that closed its output is given to exit before it is
/// reported without its exit status.
const EXIT_GRACE: Duration = Duration::from_millis(500);

/// What the reader thread saw on the child's stdout.
enum Incoming {
    /// One line, without its line feed.
    Line(String),
    /// End of file: the child closed its stdout.
    Eof,
    /// Output that is not a line of UTF-8, or a read failure.
    Invalid(String),
}

/// The child's response to one of the host's requests.
pub(crate) struct Answer {
    /// Its `result`, or its `error`.
    pub(crate) outcome: Result<Value, RpcError>,
    /// The warnings it carried: those of an `op/call` result (protocol
    /// 0.1.2); empty otherwise.
    pub(crate) warnings: Vec<Warning>,
}

/// A running child, owned by its
/// [`ExecutableExtension`](super::ExecutableExtension).
pub(crate) struct Connection {
    child: Child,
    /// Lines for the writer thread; dropping it closes the child's stdin.
    to_child: Option<Sender<String>>,
    from_child: Receiver<Incoming>,
    next_id: u64,
}

impl Connection {
    /// Starts the executable at `path` with piped stdin and stdout and
    /// inherited stderr, and the threads that serve its pipes.
    pub(crate) fn spawn(path: &Path) -> io::Result<Connection> {
        let mut child = Command::new(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let (to_child, lines) = mpsc::channel();
        let (incoming, from_child) = mpsc::channel();
        thread::Builder::new()
            .name("rdm-ext-writer".to_string())
            .spawn(move || write_lines(stdin, &lines))?;
        thread::Builder::new()
            .name("rdm-ext-reader".to_string())
            .spawn(move || read_lines(stdout, &incoming))?;
        Ok(Connection {
            child,
            to_child: Some(to_child),
            from_child,
            next_id: 1,
        })
    }

    /// The child's process ID.
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Sends request `method` with `params`, and waits until `deadline`
    /// for its response, answering every `host/*` request the child makes
    /// meanwhile through `host` (none is accepted without one).
    ///
    /// The child is judged on its own time: the deadline moves back by the
    /// time the host spends answering each of its `host/*` requests — a
    /// nested call it makes above all, which runs on its own deadline —
    /// and a [`Fault::DeadlineExceeded`] reports the deadline as set and
    /// the child's own time, without those answers. A `fixed` deadline
    /// ([`Host::deadline_is_fixed`]) does not move, and the answers count.
    ///
    /// # Errors
    ///
    /// A [`Fault`] when the child missed the deadline or broke the
    /// protocol, after killing it, or when it exited or closed its output;
    /// the connection is then dead.
    pub(crate) fn exchange(
        &mut self,
        method: &str,
        params: Value,
        started: Instant,
        deadline: Instant,
        fixed: bool,
        mut host: Option<&mut dyn Host>,
    ) -> Result<Answer, Fault> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&Message::Request {
            id,
            method: method.to_string(),
            params,
        })?;
        // The time spent answering the child's requests, not its own; none
        // under a fixed deadline.
        let mut paused = Duration::ZERO;
        loop {
            let due = deadline + paused;
            let now = Instant::now();
            if now >= due {
                return Err(self.late(started, deadline, paused));
            }
            let line = match self.from_child.recv_timeout(due - now) {
                Ok(Incoming::Line(line)) => line,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(self.late(started, deadline, paused));
                }
                Ok(Incoming::Eof) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(self.exited(method));
                }
                Ok(Incoming::Invalid(why)) => {
                    return Err(self.violated(&format!("it wrote {why} on stdout")));
                }
            };
            match decode_line(&line) {
                Ok(Message::Response {
                    id: answered,
                    outcome,
                    warnings,
                }) if answered == id => return Ok(Answer { outcome, warnings }),
                Ok(Message::Response { id: other, .. }) => {
                    return Err(self.violated(&format!(
                        "it answered request {other}, but request {id} (`{method}`) was awaited"
                    )));
                }
                Ok(Message::Request {
                    id: request,
                    method: asked,
                    params,
                }) => {
                    let Some(host) = host.as_deref_mut() else {
                        return Err(self.violated(&format!(
                            "it sent request `{asked}` while answering `{method}`, which takes \
                             none"
                        )));
                    };
                    if !asked.starts_with("host/") {
                        return Err(self.violated(&format!(
                            "it sent request `{asked}`, which is no `host/*` method"
                        )));
                    }
                    let asked_at = Instant::now();
                    let outcome = answer(host, &asked, params);
                    if !fixed {
                        paused += asked_at.elapsed();
                    }
                    self.send(&Message::Response {
                        id: request,
                        outcome,
                        warnings: Vec::new(),
                    })?;
                }
                Err(err) => {
                    return Err(self.violated(&format!("it wrote {line:?} on stdout: {err}")));
                }
            }
        }
    }

    /// Queues `message` for the writer thread.
    fn send(&mut self, message: &Message) -> Result<(), Fault> {
        let sent = self
            .to_child
            .as_ref()
            .is_some_and(|to_child| to_child.send(encode_line(message)).is_ok());
        if sent {
            Ok(())
        } else {
            Err(self.exited("its stdin"))
        }
    }

    /// Kills the child for missing `deadline`, moved back by `paused`, the
    /// time spent answering its requests, which its elapsed time leaves
    /// out.
    fn late(&mut self, started: Instant, deadline: Instant, paused: Duration) -> Fault {
        self.kill();
        Fault::DeadlineExceeded {
            deadline_ms: round_millis(deadline.saturating_duration_since(started)),
            elapsed_ms: round_millis(started.elapsed().saturating_sub(paused)),
        }
    }

    /// Kills the child for breaking the protocol.
    fn violated(&mut self, why: &str) -> Fault {
        self.kill();
        Fault::Crashed {
            message: format!("it broke the extension protocol: {why}"),
        }
    }

    /// The child closed its output before answering `method`: reaps it
    /// within a short grace, killing it otherwise.
    fn exited(&mut self, method: &str) -> Fault {
        let status = self.reap_within(EXIT_GRACE);
        let message = match status {
            Some(status) => format!("it exited ({status}) before answering `{method}`"),
            None => {
                self.kill();
                format!("it closed its output before answering `{method}`")
            }
        };
        Fault::Crashed { message }
    }

    /// Waits up to `grace` for the child to exit; its status if it did.
    fn reap_within(&mut self, grace: Duration) -> Option<ExitStatus> {
        let until = Instant::now() + grace;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if Instant::now() < until => thread::sleep(Duration::from_millis(5)),
                Ok(None) | Err(_) => return None,
            }
        }
    }

    /// Kills the child and reaps it.
    pub(crate) fn kill(&mut self) {
        self.to_child = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Shuts the child down: closes its stdin, which is the protocol's
    /// shutdown, gives it `grace` to exit, and kills it otherwise.
    pub(crate) fn shut_down(&mut self, grace: Duration) {
        self.to_child = None;
        if self.reap_within(grace).is_none() {
            self.kill();
        }
    }
}

impl Drop for Connection {
    /// A child still running when its connection goes is killed and
    /// reaped, so none outlives it as a zombie;
    /// [`shut_down`](Connection::shut_down) is the graceful way.
    fn drop(&mut self) {
        self.to_child = None;
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            self.kill();
        }
    }
}

/// `duration` in whole milliseconds, rounded to the nearest: a deadline
/// set a few microseconds before the request started still reads as the
/// deadline it was set as.
pub(crate) fn round_millis(duration: Duration) -> u64 {
    u64::try_from((duration.as_micros() + 500) / 1000).unwrap_or(u64::MAX)
}

/// The writer thread: each line from `lines`, written and flushed, until
/// the sender is dropped or the pipe breaks. Returning drops `stdin`.
fn write_lines(mut stdin: ChildStdin, lines: &Receiver<String>) {
    for mut line in lines {
        line.push('\n');
        if stdin.write_all(line.as_bytes()).is_err() || stdin.flush().is_err() {
            return;
        }
    }
}

/// The reader thread: each line of `stdout` sent to `incoming`, until end
/// of file, output that is no line of UTF-8, or nobody listening.
fn read_lines(stdout: ChildStdout, incoming: &Sender<Incoming>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut bytes = Vec::new();
        let message = match reader.read_until(b'\n', &mut bytes) {
            Ok(0) => {
                let _ = incoming.send(Incoming::Eof);
                return;
            }
            Ok(_) => {
                if bytes.last() == Some(&b'\n') {
                    bytes.pop();
                    if bytes.last() == Some(&b'\r') {
                        bytes.pop();
                    }
                }
                match String::from_utf8(bytes) {
                    Ok(line) => Incoming::Line(line),
                    Err(_) => Incoming::Invalid("output that is not UTF-8".to_string()),
                }
            }
            Err(err) => Incoming::Invalid(format!("output that could not be read ({err})")),
        };
        let stop = matches!(message, Incoming::Invalid(_));
        if incoming.send(message).is_err() || stop {
            return;
        }
    }
}
