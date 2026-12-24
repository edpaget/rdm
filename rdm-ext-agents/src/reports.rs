//! What the agents say of their sessions.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use rdm_process::End;

use crate::Environment;
use crate::agent::{Agent, Entry, Reports};
use crate::program::{self, Invocation};

/// How long an agent may take to list its sessions.
const LIMIT: Duration = Duration::from_secs(10);

/// An agent's sessions, or why they are not known.
pub type Listing = std::result::Result<Vec<Entry>, String>;

/// The listing of each agent, for one command: an agent is asked when its
/// listing is first needed, and again only by [`afresh`](Self::afresh).
pub struct Listings<'a> {
    environment: &'a Environment,
    known: RefCell<HashMap<String, Rc<Listing>>>,
}

impl<'a> Listings<'a> {
    /// The listings of agents that are found on the `PATH` of `environment`.
    /// None is asked yet.
    #[must_use]
    pub fn new(environment: &'a Environment) -> Listings<'a> {
        Listings {
            environment,
            known: RefCell::default(),
        }
    }

    /// The listing of `agent`, or `None` when it has none to give.
    #[must_use]
    pub fn of(&self, agent: &dyn Agent) -> Option<Rc<Listing>> {
        let known = self.known.borrow().get(agent.name()).cloned();
        known.or_else(|| self.afresh(agent))
    }

    /// The listing of `agent` as it is now, which [`of`](Self::of) then gives
    /// too.
    #[must_use]
    pub fn afresh(&self, agent: &dyn Agent) -> Option<Rc<Listing>> {
        let listing = Rc::new(self.ask(agent, agent.reports()?));
        self.known
            .borrow_mut()
            .insert(agent.name().to_string(), Rc::clone(&listing));
        Some(listing)
    }

    fn ask(&self, agent: &dyn Agent, reports: &dyn Reports) -> Listing {
        let name = agent.program();
        let failed = |reason: String| format!("the sessions of {name} cannot be listed: {reason}");
        let program = crate::path::find(name, self.environment.path.as_deref())
            .ok_or_else(|| failed(format!("`{name}` was not found on PATH")))?;
        let run = program::run(&Invocation {
            program: &program,
            arguments: &reports.arguments(),
            directory: None,
            removed_variables: &[],
            store: agent
                .background()
                .and_then(|mode| mode.store(self.environment)),
            limit: LIMIT,
        })
        .map_err(|err| failed(err.to_string()))?;
        match run.end {
            End::Exited(status) if status.success() => reports
                .read(&String::from_utf8_lossy(&run.stdout))
                .map_err(failed),
            _ => Err(failed(program::said(name, &run))),
        }
    }
}
