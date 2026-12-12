//! The extension transport's conformance fixture as an executable
//! extension: it serves [`ScenarioExtension`] over stdin and stdout with
//! [`rdm_host::protocol::serve`].
//!
//! It reads its [`Scenario`] from `<its own path>.json`, appends
//! `start <pid>` to the scenario's start log when it starts and
//! `exit <pid>` when its stdin closes, and exits with status 2 at once when
//! the scenario says `fail_start`.

use std::fs::OpenOptions;
use std::io::Write;
use std::process::ExitCode;

use rdm_devtools::ext_fixture::{Scenario, ScenarioExtension};

/// Appends `line` to the scenario's start log, if it names one.
fn log(scenario: &Scenario, line: &str) {
    if let Some(path) = &scenario.start_log
        && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}

fn main() -> ExitCode {
    let scenario = std::env::current_exe()
        .ok()
        .and_then(|exe| std::fs::read_to_string(Scenario::sidecar(&exe)).ok())
        .and_then(|text| serde_json::from_str::<Scenario>(&text).ok());
    let Some(scenario) = scenario else {
        eprintln!("rdm-devtools-ext-fixture: no readable scenario at <its own path>.json");
        return ExitCode::from(3);
    };
    let pid = std::process::id();
    log(&scenario, &format!("start {pid}"));
    if scenario.fail_start {
        eprintln!("rdm-devtools-ext-fixture: failing to start, as the scenario says");
        return ExitCode::from(2);
    }
    let served = rdm_host::protocol::serve(ScenarioExtension::new(scenario.clone()));
    log(&scenario, &format!("exit {pid}"));
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rdm-devtools-ext-fixture: {err}");
            ExitCode::from(1)
        }
    }
}
