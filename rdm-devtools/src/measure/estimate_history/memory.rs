//! The peak memory of the model server.
//!
//! What the server says of itself is no measure: it may leave out weights that
//! are mapped from a file, and what a runner needs beside them. Resident
//! memory leaves out what Apple's MLX holds on the GPU. The kernel counts both.
//! So on macOS its `footprint` is asked about the process that listens on the
//! server's port and about its children, one of which runs the model. For each
//! it says the highest use since the process began (`phys_footprint_peak`),
//! the GPU included, and how much of its files it holds in memory without
//! having changed them (`clean`), which that leaves out: the mapped weights.
//!
//! The peak lasts as long as the process, so asking once after an answer is
//! enough, and nothing is sampled. It must be asked before the model is
//! unloaded, because its process ends then.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde::Deserialize;

use crate::process::{Hooks, ProcessSpec, RunError, run_bounded};

/// How long one command that measures may take. That is far more than a reading
/// needs, and one that hangs must not hold up the scoring for long.
const LIMIT: Duration = Duration::from_secs(30);

/// How the peak is measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gauge {
    /// By macOS's `footprint`, of the server on this port.
    Footprint(u16),
    /// By a shell command that prints a number of bytes.
    Command(String),
    /// Not at all.
    None,
}

impl Gauge {
    /// The gauge for the server on `port`: `command` if there is one, else
    /// what this system has.
    #[must_use]
    pub fn new(command: Option<String>, port: u16) -> Self {
        match command {
            Some(command) => Self::Command(command),
            None if cfg!(target_os = "macos") => Self::Footprint(port),
            None => Self::None,
        }
    }

    /// The peak so far, in bytes; `None` where it is not measured.
    ///
    /// # Errors
    ///
    /// When it should be measured and cannot be, also because a command that
    /// measures it took more than 30 seconds.
    pub fn peak(&self) -> Result<Option<u64>, String> {
        self.peak_within(LIMIT)
    }

    /// The same with another `limit` for each command.
    fn peak_within(&self, limit: Duration) -> Result<Option<u64>, String> {
        match self {
            Self::None => Ok(None),
            Self::Command(command) => {
                let command = ProcessSpec::new("sh").args(["-c", command]);
                let printed = output("the --memory-cmd", command, limit)?;
                let bytes = printed.trim().parse();
                bytes
                    .map(Some)
                    .map_err(|_| "the --memory-cmd did not print a number of bytes".to_owned())
            }
            Self::Footprint(port) => {
                // lsof exits with 1 when it finds nothing, and also for a
                // warning beside what it found.
                let lsof = ProcessSpec::new("sh").args([
                    "-c",
                    r#"/usr/sbin/lsof -nP "-iTCP:$1" -sTCP:LISTEN -t || true"#,
                    "lsof",
                    &port.to_string(),
                ]);
                let servers = pids(&output("lsof", lsof, limit)?);
                if servers.is_empty() {
                    return Err("no process of yours listens on the scorer's port".to_owned());
                }
                let ps = ProcessSpec::new("/bin/ps").args(["-axo", "pid=,ppid="]);
                let all = output("ps", ps, limit)?;
                footprint(&with_children(servers, &all), limit).map(Some)
            }
        }
    }
}

/// What a command printed that may take `limit`. An error calls it `what`.
fn output(what: &str, command: ProcessSpec, limit: Duration) -> Result<String, String> {
    match run_bounded(&command.timeout(limit), Hooks::new()) {
        Ok(out) => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Err(RunError::TimedOut(limit)) => Err(format!(
            "{what} did not end within {} s",
            limit.as_secs_f64()
        )),
        Err(e) => Err(format!("{what} failed: {e}")),
    }
}

fn pids(text: &str) -> BTreeSet<u32> {
    text.split_whitespace()
        .filter_map(|p| p.parse().ok())
        .collect()
}

/// `processes` with their children, and the children of those. `all` has a
/// line for each process, with its id and its parent's.
fn with_children(mut processes: BTreeSet<u32>, all: &str) -> BTreeSet<u32> {
    let parents: Vec<(u32, u32)> = all
        .lines()
        .filter_map(|line| {
            let mut ids = line.split_whitespace().map(str::parse);
            Some((ids.next()?.ok()?, ids.next()?.ok()?))
        })
        .collect();
    loop {
        let before = processes.len();
        for (pid, parent) in &parents {
            if processes.contains(parent) {
                processes.insert(*pid);
            }
        }
        if processes.len() == before {
            return processes;
        }
    }
}

fn footprint(processes: &BTreeSet<u32>, limit: Duration) -> Result<u64, String> {
    let file = tempfile::NamedTempFile::new().map_err(|e| format!("no temporary file: {e}"))?;
    let command = ProcessSpec::new("/usr/bin/footprint")
        .arg("-j")
        .arg(file.path())
        .args(processes.iter().map(u32::to_string));
    output("footprint", command, limit)?;
    let json = std::fs::read(file.path()).map_err(|e| format!("footprint wrote nothing: {e}"))?;
    peak_of(&json, processes.len())
}

/// The sum over the processes in what `footprint -j` wrote about `asked` of
/// them.
fn peak_of(json: &[u8], asked: usize) -> Result<u64, String> {
    #[derive(Deserialize)]
    struct Footprint {
        #[serde(rename = "bytes per unit")]
        unit: u64,
        processes: Vec<Process>,
    }
    #[derive(Deserialize)]
    struct Process {
        categories: BTreeMap<String, Category>,
        auxiliary: Auxiliary,
    }
    #[derive(Deserialize)]
    struct Category {
        clean: u64,
    }
    #[derive(Deserialize)]
    struct Auxiliary {
        phys_footprint_peak: u64,
    }
    let read: Footprint = serde_json::from_slice(json)
        .map_err(|e| format!("the output of footprint is not as expected: {e}"))?;
    if read.processes.is_empty() || read.processes.len() < asked {
        return Err("footprint could not look at every process of the scorer".to_owned());
    }
    let of = |p: &Process| {
        let clean: u64 = p.categories.values().map(|c| c.clean).sum();
        p.auxiliary.phys_footprint_peak + clean
    };
    Ok(read.processes.iter().map(of).sum::<u64>() * read.unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_peak_is_what_each_process_took_at_most_and_its_mapped_files() {
        let json = br#"{
            "unit": "byte",
            "bytes per unit": 1,
            "processes": [
                {
                    "name": "runner",
                    "pid": 11,
                    "footprint": 900,
                    "categories": {
                        "mapped file": {"dirty": 0, "clean": 5000, "regions": 7},
                        "Untagged": {"dirty": 900, "clean": 20, "regions": 3}
                    },
                    "auxiliary": {"phys_footprint": 900, "phys_footprint_peak": 1700}
                },
                {
                    "name": "server",
                    "pid": 10,
                    "footprint": 30,
                    "categories": {"Untagged": {"dirty": 30, "clean": 4, "regions": 1}},
                    "auxiliary": {"phys_footprint": 30, "phys_footprint_peak": 50}
                }
            ]
        }"#;
        assert_eq!(peak_of(json, 2), Ok(1700 + 5020 + 50 + 4));
        assert!(peak_of(json, 3).is_err(), "one is missing");
    }

    #[test]
    fn the_children_of_the_server_are_found() {
        // 13 is a child of a child, listed before its parent.
        let all = "    1     0\n   13    12\n   12    10\n   10     1\n   20     1\n";
        let found = with_children(BTreeSet::from([10]), all);
        assert_eq!(found, BTreeSet::from([10, 12, 13]));
    }

    #[test]
    fn a_command_prints_the_bytes() {
        let peak = |command: &str| Gauge::Command(command.to_owned()).peak();
        assert_eq!(peak("echo 5000000000"), Ok(Some(5_000_000_000)));
        assert!(peak("echo much").is_err());
        assert!(peak("exit 1").is_err());
        assert_eq!(Gauge::None.peak(), Ok(None));
    }

    #[test]
    fn a_command_that_hangs_measures_nothing() {
        let hangs = Gauge::Command("sleep 5; echo 7".to_owned());
        let e = hangs
            .peak_within(Duration::from_millis(200))
            .expect_err("ended");
        assert_eq!(e, "the --memory-cmd did not end within 0.2 s");
    }
}
