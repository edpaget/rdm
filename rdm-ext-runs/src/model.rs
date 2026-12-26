//! The run kind's typed view: the frontmatter of a run record.

use std::collections::HashSet;
use std::fmt;
use std::str::FromStr;

use rdm_core::document::DeclaredKeys;
use rdm_core::model::{Effort, ParseError};
use rdm_kernel::Timestamp;
use rdm_kernel::frontmatter::{Nested, NestedKeys, Same, struct_fields};
use serde::{Deserialize, Serialize};

/// Which lane driver opened a [`Run`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunDriver {
    /// The `rdm-autopilot` drive loop, advancing a roadmap phase by phase.
    Autopilot,
    /// A single `rdm-dispatch-phase` dispatch of one phase or task.
    DispatchPhase,
}

impl fmt::Display for RunDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunDriver::Autopilot => write!(f, "autopilot"),
            RunDriver::DispatchPhase => write!(f, "dispatch-phase"),
        }
    }
}

impl FromStr for RunDriver {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "autopilot" => Ok(RunDriver::Autopilot),
            "dispatch-phase" => Ok(RunDriver::DispatchPhase),
            other => Err(ParseError::new(
                "run driver",
                other,
                "autopilot or dispatch-phase",
            )),
        }
    }
}

/// Lifecycle status of a [`Run`].
///
/// A run is `open` from the moment it is recorded and moves to `closed`
/// (the driver finished and said why) or `abandoned` (the driver was
/// interrupted). A run left `open` — its session died before closing it —
/// still loads and is reported as incomplete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunStatus {
    /// Recorded and not yet closed.
    Open,
    /// Closed by its driver with a stop reason. Terminal.
    Closed,
    /// Marked interrupted by its driver or an operator. Terminal.
    Abandoned,
}

impl RunStatus {
    /// Returns `true` for terminal states (`Closed` or `Abandoned`).
    ///
    /// A terminal run accepts no further unit or close writes. Mirrors
    /// `rdm_ext_reviews::model::ReviewState::is_terminal`.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, RunStatus::Closed | RunStatus::Abandoned)
    }
}

impl fmt::Display for RunStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunStatus::Open => write!(f, "open"),
            RunStatus::Closed => write!(f, "closed"),
            RunStatus::Abandoned => write!(f, "abandoned"),
        }
    }
}

impl FromStr for RunStatus {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "open" => Ok(RunStatus::Open),
            "closed" => Ok(RunStatus::Closed),
            "abandoned" => Ok(RunStatus::Abandoned),
            other => Err(ParseError::new(
                "run status",
                other,
                "open, closed, or abandoned",
            )),
        }
    }
}

/// The plan item a [`Run`] drives: exactly one roadmap or one task.
///
/// Flattened into the run's frontmatter as a single `roadmap: <slug>` or
/// `task: <slug>` key. Existence is checked when a run is *recorded*, never
/// when it is loaded, so a run whose roadmap was later deleted or archived
/// still loads — the same dangling-target policy as
/// [`ReviewTarget`](rdm_core::model::ReviewTarget).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunTarget {
    /// A roadmap, driven phase by phase.
    Roadmap(String),
    /// A standalone task.
    Task(String),
}

impl RunTarget {
    /// The roadmap slug, when this target is a roadmap.
    #[must_use]
    pub fn roadmap(&self) -> Option<&str> {
        match self {
            RunTarget::Roadmap(slug) => Some(slug),
            RunTarget::Task(_) => None,
        }
    }

    /// The task slug, when this target is a task.
    #[must_use]
    pub fn task(&self) -> Option<&str> {
        match self {
            RunTarget::Task(slug) => Some(slug),
            RunTarget::Roadmap(_) => None,
        }
    }

    /// The target in the CLI's item vocabulary: `roadmap/<slug>` or
    /// `task/<slug>`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_runs::model::RunTarget;
    ///
    /// assert_eq!(RunTarget::Roadmap("auth".into()).label(), "roadmap/auth");
    /// assert_eq!(RunTarget::Task("fix-bug".into()).label(), "task/fix-bug");
    /// ```
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            RunTarget::Roadmap(slug) => format!("roadmap/{slug}"),
            RunTarget::Task(slug) => format!("task/{slug}"),
        }
    }
}

impl fmt::Display for RunTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// One dispatched unit of work within a [`Run`]: a phase (by stem) on a
/// roadmap run, or the task itself on a task run.
///
/// A rework re-dispatch of the same unit is a *new* entry with the next
/// `attempt` ordinal, never a mutation of the earlier one. An entry with no
/// `ended` timestamp is incomplete (see [`RunUnit::is_complete`]). While
/// open, a unit can collect [`RunRound`] entries recording the profile each
/// of its rounds ran on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunUnit {
    /// Phase stem, or the task slug for a task run.
    pub unit: String,
    /// 1-based ordinal of this entry among the run's entries for `unit`.
    pub attempt: u32,
    /// When the unit's dispatch started.
    pub started: Timestamp,
    /// When the unit's dispatch ended; absent until `unit-end`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<Timestamp>,
    /// The lane's outcome for the unit (free-form, e.g. `reviewed`,
    /// `rework`, `escalated`); absent until `unit-end`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// The profile each round of this unit ran on, in the order recorded.
    /// Omitted from the file when empty, so a unit with no round entries —
    /// including one recorded before round entries existed — serializes as
    /// it always has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<RunRound>,
}

/// The profile one round of a [`RunUnit`] ran on: which dispatch step, on
/// which model and effort, in which round.
///
/// Plain data: the run operations validate the shape when an entry is
/// recorded but attach no meaning to the values — they never check round
/// ordering or compare rounds, so comparing them is the reader's job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRound {
    /// The dispatch step the round resolved, in the vocabulary
    /// `rdm model resolve` accepts (e.g. `implement`, `implement-rework`).
    /// Stored as a string so a later change to the step vocabulary never
    /// stops an existing run file from loading.
    pub step: String,
    /// The model id rdm **requested** for the round, as model policy
    /// resolved it — never the transcript's `message.model`, which is
    /// whatever the gateway answered with.
    pub model: String,
    /// The reasoning effort the round requested.
    pub effort: Effort,
    /// The round number: 0 is the unit's initial resolution of a step,
    /// higher numbers are its revise/rework rounds.
    pub round: u32,
    /// The provider the round was routed to, when the lane recorded one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

impl RunUnit {
    /// Returns `true` once the unit has an end timestamp.
    ///
    /// The single definition of a finished unit, shared by CLI rendering and
    /// the spend join.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.ended.is_some()
    }
}

/// Frontmatter for a run record (`runs/<id>.md`).
///
/// A run records **what ran, where, when**: which driver drove which
/// roadmap or task, in which sessions, and — per dispatched unit — over
/// which time window with what outcome, plus optional round entries
/// ([`RunRound`]) naming the profile each of the unit's rounds ran on. It
/// carries no prose: the body is always empty. Timestamps keep sub-second
/// precision, because spend is attributed to units by time window.
///
/// `rdm describe run` lists its keys from
/// [`crate::kind::run_entity`], the run kind's `describe` hook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Timestamp-based identifier, unique within the project (e.g.
    /// `2026-09-24-1530-a1b2`); also the file stem.
    pub id: String,
    /// Project this run belongs to.
    pub project: String,
    /// Which lane driver opened the run.
    pub driver: RunDriver,
    /// The roadmap or task the run drives (a `roadmap:` or `task:` key).
    #[serde(flatten)]
    pub target: RunTarget,
    /// The raw uuid of the Claude Code session that recorded the run, when
    /// known. Absent when neither `--session-uuid` nor
    /// `CLAUDE_CODE_SESSION_ID` supplied one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_uuid: Option<String>,
    /// The sessions of the run that its host noted, in the order first seen;
    /// see [`add_sessions`](Self::add_sessions). Omitted from the file when
    /// empty, as in a run recorded before the key existed.
    /// [`sessions`](Self::sessions) reads both keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_uuids: Vec<String>,
    /// Free-form invocation arguments of the driver, when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
    /// Lifecycle status.
    pub status: RunStatus,
    /// When the run was recorded.
    pub started: Timestamp,
    /// When the run was closed or abandoned; absent while open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<Timestamp>,
    /// Why the run stopped; absent while open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    /// Dispatched units, in the order they started.
    #[serde(default)]
    pub units: Vec<RunUnit>,
}

/// The top-level keys a [`Run`] reads. Serde reads a struct with a
/// flattened field as a map and states no field list, so they are named
/// here: [`RunTarget`] contributes `roadmap` and `task`.
const RUN_KEYS: &[&str] = &[
    "id",
    "project",
    "driver",
    "roadmap",
    "task",
    "session_uuid",
    "session_uuids",
    "args",
    "status",
    "started",
    "ended",
    "stop_reason",
    "units",
];

impl DeclaredKeys for Run {
    fn declared_keys() -> &'static [&'static str] {
        RUN_KEYS
    }

    fn nested() -> &'static [Nested] {
        &[Nested {
            key: "units",
            keys: NestedKeys::Struct(struct_fields::<RunUnit>),
            same: Same::Keys(&["unit", "attempt"]),
            // Rounds are only ever added at the end.
            nested: &[Nested {
                key: "rounds",
                keys: NestedKeys::Struct(struct_fields::<RunRound>),
                same: Same::Position,
                nested: &[],
            }],
        }]
    }
}

impl Run {
    /// Returns `true` once the run has been closed or abandoned.
    ///
    /// A run still `open` is incomplete — either in flight or left behind by
    /// an interrupted session. The single definition shared by run
    /// rendering and the spend join.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.status.is_terminal()
    }

    /// Every session the run names, each once: the one that recorded it, then
    /// those its host noted. A run with none cannot be joined to spend.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_runs::model::{Run, RunDriver, RunStatus, RunTarget};
    ///
    /// let run = Run {
    ///     id: "r1".into(),
    ///     project: "demo".into(),
    ///     driver: RunDriver::Autopilot,
    ///     target: RunTarget::Roadmap("auth".into()),
    ///     session_uuid: Some("main".into()),
    ///     session_uuids: vec!["planner".into(), "main".into()],
    ///     args: None,
    ///     status: RunStatus::Open,
    ///     started: rdm_kernel::Timestamp::now(),
    ///     ended: None,
    ///     stop_reason: None,
    ///     units: vec![],
    /// };
    /// assert_eq!(run.sessions(), ["main", "planner"]);
    /// ```
    #[must_use]
    pub fn sessions(&self) -> Vec<&str> {
        let noted = self.session_uuids.iter().map(String::as_str);
        each_session_once(self.session_uuid.as_deref(), noted)
    }

    /// Adds the sessions of `ids` that the run does not name yet, in their
    /// order. Returns whether there was one.
    ///
    /// An id that can name no transcript, such as `../x`, is added like any
    /// other: the cost report then says that it was not counted, which nothing
    /// would if it were dropped here.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_ext_runs::model::{Run, RunDriver, RunStatus, RunTarget};
    ///
    /// let mut run = Run {
    ///     id: "r1".into(),
    ///     project: "demo".into(),
    ///     driver: RunDriver::Autopilot,
    ///     target: RunTarget::Roadmap("auth".into()),
    ///     session_uuid: None,
    ///     session_uuids: vec!["main".into()],
    ///     args: None,
    ///     status: RunStatus::Open,
    ///     started: rdm_kernel::Timestamp::now(),
    ///     ended: None,
    ///     stop_reason: None,
    ///     units: vec![],
    /// };
    /// assert!(run.add_sessions(&["main".into(), "planner".into()]));
    /// assert_eq!(run.session_uuids, ["main", "planner"]);
    /// assert!(!run.add_sessions(&["planner".into(), String::new()]));
    /// ```
    pub fn add_sessions(&mut self, ids: &[String]) -> bool {
        // docs/specs/plan-data/run-file.md#session
        // This decides which of the ids that a host noted a run gets: each
        // that is not empty and that neither key names already.
        let before = self.session_uuids.len();
        for id in ids {
            if !id.is_empty()
                && self.session_uuid.as_ref() != Some(id)
                && !self.session_uuids.contains(id)
            {
                self.session_uuids.push(id.clone());
            }
        }
        self.session_uuids.len() != before
    }
}

/// The sessions of a run, each once: the one that recorded it, then those its
/// host noted. The typed run and the views, which read a run's JSON, both get
/// them from here, so that they name and count the same.
pub(crate) fn each_session_once<'a>(
    recorded: Option<&'a str>,
    noted: impl Iterator<Item = &'a str>,
) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    recorded
        .into_iter()
        .chain(noted)
        .filter(|id| seen.insert(*id))
        .collect()
}

#[cfg(test)]
mod tests {
    use rdm_kernel::frontmatter::{from_frontmatter as from_str, to_string};

    use super::*;

    #[test]
    fn run_driver_and_status_display_from_str_round_trip() {
        for d in [RunDriver::Autopilot, RunDriver::DispatchPhase] {
            assert_eq!(d.to_string().parse::<RunDriver>().unwrap(), d);
            let yaml = to_string(&d).unwrap();
            assert_eq!(yaml.trim(), d.to_string());
        }
        for s in [RunStatus::Open, RunStatus::Closed, RunStatus::Abandoned] {
            assert_eq!(s.to_string().parse::<RunStatus>().unwrap(), s);
            let yaml = to_string(&s).unwrap();
            assert_eq!(yaml.trim(), s.to_string());
        }
        assert!("paused".parse::<RunStatus>().is_err());
        assert!("manual".parse::<RunDriver>().is_err());
        assert!(!RunStatus::Open.is_terminal());
        assert!(RunStatus::Closed.is_terminal());
        assert!(RunStatus::Abandoned.is_terminal());
    }

    fn sample_run(target: RunTarget) -> Run {
        Run {
            id: "2026-09-24-1530-a1b2".to_string(),
            project: "rdm".to_string(),
            driver: RunDriver::Autopilot,
            target,
            session_uuid: None,
            session_uuids: vec![],
            args: None,
            status: RunStatus::Open,
            started: "2026-09-24T15:30:12.345Z".parse().unwrap(),
            ended: None,
            stop_reason: None,
            units: vec![],
        }
    }

    #[test]
    fn run_target_serializes_as_a_single_roadmap_or_task_key() {
        let run = sample_run(RunTarget::Roadmap("auth".to_string()));
        let yaml = to_string(&run).unwrap();
        assert!(yaml.contains("roadmap: auth"), "{yaml}");
        assert!(!yaml.contains("task:"), "{yaml}");
        assert_eq!(from_str::<Run>(&yaml).unwrap(), run);

        let run = sample_run(RunTarget::Task("fix-bug".to_string()));
        let yaml = to_string(&run).unwrap();
        assert!(yaml.contains("task: fix-bug"), "{yaml}");
        assert!(!yaml.contains("roadmap:"), "{yaml}");
        assert_eq!(from_str::<Run>(&yaml).unwrap(), run);
    }

    /// The flattened target makes serde buffer the target's key and every key
    /// the run does not declare before it knows their types.
    #[test]
    fn a_run_reads_hand_written_scalars_in_declared_and_undeclared_keys() {
        use rdm_kernel::frontmatter::{read_typed_with_entries, write_entries};

        for value in [
            "'3'",
            "!foo 3",
            "!foo",
            "!int '3'",
            "!!null none",
            "99999999999999999999",
            "0x10000000000000000",
        ] {
            let yaml = format!(
                "id: r\nproject: rdm\ndriver: autopilot\nroadmap: '3'\nargs: !foo a\n\
                 status: open\nstarted: 2026-09-24T15:30:12.345Z\nunits:\n\
                 - unit: '3'\n  attempt: '3'\n  started: 2026-09-24T15:30:12.345Z\n  \
                 extra: {value}\nextra: {value}\n"
            );
            let (run, entries) = read_typed_with_entries::<Run>(&yaml).unwrap();
            assert_eq!(run.target, RunTarget::Roadmap("3".to_string()), "{value}");
            assert_eq!(run.args.as_deref(), Some("a"), "{value}");
            assert_eq!(run.units[0].unit, "3", "{value}");
            assert_eq!(run.units[0].attempt, 3, "{value}");
            assert_eq!(write_entries(&entries).unwrap(), yaml);
        }

        // In the target itself: text is read, a number is not one.
        let target = |value: &str| {
            let yaml = format!(
                "id: r\nproject: rdm\ndriver: autopilot\ntask: {value}\nstatus: open\n\
                 started: 2026-09-24T15:30:12.345Z\n"
            );
            from_str::<Run>(&yaml).map(|run| run.target)
        };
        for (value, slug) in [
            ("!str 3", "3"),
            ("0X1F", "0X1F"),
            ("0x10000000000000000", "0x10000000000000000"),
        ] {
            assert_eq!(target(value).unwrap(), RunTarget::Task(slug.to_string()));
        }
        assert!(target("3").is_err());
        assert!(target("99999999999999999999").is_err());
    }

    #[test]
    fn run_timestamps_keep_sub_second_precision() {
        let run = sample_run(RunTarget::Roadmap("auth".to_string()));
        let yaml = to_string(&run).unwrap();
        let back: Run = from_str(&yaml).unwrap();
        assert_eq!(back.started.as_jiff().subsec_millisecond(), 345);
    }

    #[test]
    fn run_and_unit_completeness() {
        let mut run = sample_run(RunTarget::Roadmap("auth".to_string()));
        assert!(!run.is_complete());
        run.status = RunStatus::Abandoned;
        assert!(run.is_complete());
        let mut unit = RunUnit {
            unit: "phase-1-design".to_string(),
            attempt: 1,
            started: run.started,
            ended: None,
            outcome: None,
            rounds: vec![],
        };
        assert!(!unit.is_complete());
        unit.ended = Some(run.started);
        assert!(unit.is_complete());
    }

    #[test]
    fn run_unit_without_rounds_key_deserializes_with_no_rounds() {
        let yaml = "unit: phase-1-design\nattempt: 1\nstarted: 2026-09-24T15:31:00Z\nended: 2026-09-24T15:40:00Z\noutcome: reviewed\n";
        let unit: RunUnit = from_str(yaml).unwrap();
        assert!(unit.rounds.is_empty());
        assert_eq!(unit.outcome.as_deref(), Some("reviewed"));
    }

    #[test]
    fn run_unit_with_no_rounds_omits_the_key_when_serialized() {
        let yaml = "unit: phase-1-design\nattempt: 1\nstarted: 2026-09-24T15:31:00Z\n";
        let unit: RunUnit = from_str(yaml).unwrap();
        let out = to_string(&unit).unwrap();
        let value: serde_json::Value = from_str(&out).unwrap();
        assert!(value.get("rounds").is_none(), "{out}");
        let back: RunUnit = from_str(&out).unwrap();
        assert_eq!(back, unit);
    }

    #[test]
    fn run_round_round_trips_with_and_without_provider() {
        let started = "2026-09-24T15:31:00Z".parse().unwrap();
        let unit = RunUnit {
            unit: "phase-1-design".to_string(),
            attempt: 1,
            started,
            ended: None,
            outcome: None,
            rounds: vec![
                RunRound {
                    step: "implement".to_string(),
                    model: "opus".to_string(),
                    effort: Effort::Medium,
                    round: 0,
                    provider: None,
                },
                RunRound {
                    step: "implement-rework".to_string(),
                    model: "fable".to_string(),
                    effort: Effort::High,
                    round: 1,
                    provider: Some("anthropic".to_string()),
                },
            ],
        };
        let out = to_string(&unit).unwrap();
        let back: RunUnit = from_str(&out).unwrap();
        assert_eq!(back, unit);
        let value: serde_json::Value = from_str(&out).unwrap();
        let rounds = value.get("rounds").and_then(|r| r.as_array()).unwrap();
        assert!(rounds[0].get("provider").is_none(), "{out}");
        assert_eq!(
            rounds[1].get("provider").and_then(|p| p.as_str()),
            Some("anthropic")
        );
    }

    #[test]
    fn a_run_names_each_of_its_sessions_once() {
        let ids = |ids: &[&str]| -> Vec<String> { ids.iter().map(ToString::to_string).collect() };
        let mut run = sample_run(RunTarget::Roadmap("auth".to_string()));
        assert!(run.sessions().is_empty());

        // In the order first seen, without a repeat or an empty id. One that
        // can name no transcript is kept.
        assert!(run.add_sessions(&ids(&["b", "", "a", "b", "../x"])));
        assert_eq!(run.session_uuids, ["b", "a", "../x"]);
        assert_eq!(run.sessions(), ["b", "a", "../x"]);
        assert!(!run.add_sessions(&ids(&["a", "", "b"])));
        assert!(run.add_sessions(&ids(&["a", "c"])));
        assert_eq!(run.sessions(), ["b", "a", "../x", "c"]);

        // The session that recorded the run comes first and is not repeated.
        run.session_uuid = Some("a".to_string());
        assert_eq!(run.sessions(), ["a", "b", "../x", "c"]);
        let mut run = sample_run(RunTarget::Roadmap("auth".to_string()));
        run.session_uuid = Some("main".to_string());
        assert_eq!(run.sessions(), ["main"]);
        assert!(!run.add_sessions(&ids(&["main"])));
        assert!(run.session_uuids.is_empty());
    }

    #[test]
    fn a_run_without_noted_sessions_writes_no_list() {
        for session in ["", "session_uuid: s1\n"] {
            let yaml = format!(
                "id: r1\nproject: rdm\ndriver: autopilot\nroadmap: auth\n{session}\
                 status: open\nstarted: 2026-09-24T15:30:12.345Z\nunits: []\n"
            );
            let run: Run = from_str(&yaml).unwrap();
            assert!(run.session_uuids.is_empty());
            assert_eq!(to_string(&run).unwrap(), yaml);
        }
    }

    #[test]
    fn describe_run_fields_match() {
        // `roadmap` and `task` are mutually exclusive keys, so one sample of
        // each target kind together covers every described field.
        let mut serde_keys = HashSet::new();
        for target in [
            RunTarget::Roadmap("alpha".to_string()),
            RunTarget::Task("fix".to_string()),
        ] {
            let run = Run {
                session_uuid: Some("sess".to_string()),
                session_uuids: vec!["agent".to_string()],
                args: Some("alpha".to_string()),
                status: RunStatus::Closed,
                ended: Some(Timestamp::now()),
                stop_reason: Some("done".to_string()),
                ..sample_run(target)
            };
            let value = serde_json::to_value(run).unwrap();
            for k in value.as_object().unwrap().keys() {
                serde_keys.insert(k.clone());
            }
        }
        let describe_keys: HashSet<String> = crate::kind::run_entity()
            .fields
            .iter()
            .map(|f| f.name.to_string())
            .collect();
        assert_eq!(serde_keys, describe_keys);
    }
}
