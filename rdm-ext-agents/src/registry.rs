//! The agents and places there are, and which of them go together.

use crate::agent::claude::Claude;
use crate::agent::codex::Codex;
use crate::agent::pi::Pi;
use crate::agent::{Agent, LaunchOption};
use crate::config::EditorSettings;
use crate::place::Place;
use crate::place::background::Background;
use crate::place::editor::Editor;
use crate::place::tmux::Tmux;
use crate::{Environment, Error, Result};

/// The agents and places a launch chooses from.
pub struct Registry {
    agents: Vec<Box<dyn Agent>>,
    places: Vec<Box<dyn Place>>,
}

impl Registry {
    /// A registry of `agents` and `places`.
    #[must_use]
    pub fn new(agents: Vec<Box<dyn Agent>>, places: Vec<Box<dyn Place>>) -> Registry {
        Registry { agents, places }
    }

    /// What rdm ships: Claude, Codex and Pi, each in tmux and in the user's
    /// editor, and Claude in the background too, for a caller with
    /// `environment`. `editor` is where the editor's commands come from.
    #[must_use]
    pub fn builtin(environment: &Environment, editor: EditorSettings) -> Registry {
        Registry::new(
            vec![Box::new(Claude), Box::new(Codex), Box::new(Pi)],
            vec![
                Box::new(Tmux::new(environment)),
                Box::new(Background::new(environment)),
                Box::new(Editor::new(environment, editor)),
            ],
        )
    }

    /// The agent called `name`.
    #[must_use]
    pub fn agent(&self, name: &str) -> Option<&dyn Agent> {
        self.agents
            .iter()
            .map(Box::as_ref)
            .find(|agent| agent.name() == name)
    }

    /// The names of all agents.
    #[must_use]
    pub fn agent_names(&self) -> Vec<&str> {
        self.agents.iter().map(|agent| agent.name()).collect()
    }

    /// The names of all places.
    #[must_use]
    pub fn place_names(&self) -> Vec<&str> {
        self.places.iter().map(|place| place.name()).collect()
    }

    /// The place called `name`.
    #[must_use]
    pub fn place(&self, name: &str) -> Option<&dyn Place> {
        self.places
            .iter()
            .map(Box::as_ref)
            .find(|place| place.name() == name)
    }

    /// The agent and the place of those names, once it is certain that they
    /// go together and that both take `options`.
    ///
    /// # Errors
    ///
    /// - [`Error::UnknownAgent`] when there is no agent called `agent`;
    /// - [`Error::UnknownPlace`] when there is no place called `place`;
    /// - [`Error::UnsupportedPair`] when that agent cannot run in that place,
    ///   with the places it can run in;
    /// - [`Error::OptionNotCarried`] when the place cannot pass on one of
    ///   `options`, naming the first such;
    /// - [`Error::UnsupportedOption`] when the agent does not take one of
    ///   `options`, naming the first such.
    ///
    /// The first two carry the pairs that work.
    pub fn pair(
        &self,
        agent: &str,
        place: &str,
        options: &[LaunchOption],
    ) -> Result<(&dyn Agent, &dyn Place)> {
        let found = self.agent(agent).ok_or_else(|| Error::UnknownAgent {
            agent: agent.to_string(),
            pairs: self.pairs(),
        })?;
        let shown = self.place(place).ok_or_else(|| Error::UnknownPlace {
            place: place.to_string(),
            pairs: self.pairs(),
        })?;
        if !found.places().contains(&place) {
            return Err(Error::UnsupportedPair {
                agent: agent.to_string(),
                place: place.to_string(),
                places: self
                    .place_names()
                    .into_iter()
                    .filter(|name| found.places().contains(name))
                    .map(str::to_string)
                    .collect(),
            });
        }
        if let Some(option) = options.iter().find(|o| shown.refused_options().contains(o)) {
            return Err(Error::OptionNotCarried {
                place: place.to_string(),
                option: option.flag(),
            });
        }
        if let Some(option) = options.iter().find(|o| !found.options().contains(o)) {
            return Err(Error::UnsupportedOption {
                agent: agent.to_string(),
                option: option.flag(),
            });
        }
        Ok((found, shown))
    }

    /// Every pair that works, as `<agent> in <place>`.
    fn pairs(&self) -> Vec<String> {
        self.agents
            .iter()
            .flat_map(|agent| {
                self.places
                    .iter()
                    .filter(|place| agent.places().contains(&place.name()))
                    .map(|place| format!("{} in {}", agent.name(), place.name()))
            })
            .collect()
    }
}
