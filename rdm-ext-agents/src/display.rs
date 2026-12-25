//! The output of the `rdm agent` commands in the shared rendering
//! vocabulary: each builder reads what its operation returned.

use rdm_host::View;
use serde::Deserialize;
use serde_json::Value;

use crate::place::editor::Editor;
use crate::sessions::Session;

/// `agent.launch`: whether a session was started, and the session.
///
/// # Errors
///
/// [`serde_json::Error`] when `output` is not a launch's.
pub fn launch(output: &Value) -> Result<View, serde_json::Error> {
    #[derive(Deserialize)]
    struct Launched {
        session: Session,
        started: bool,
    }
    let Launched { session, started } = serde_json::from_value(output.clone())?;
    let said = if started {
        format!("Started session {}.", session.id)
    } else {
        format!(
            "Session {} already runs under that label: nothing was started.",
            session.id
        )
    };
    Ok(View::new().paragraph(said).fields(fields_of(session)))
}

/// What a launch and a registration show of `session` beside its id.
fn fields_of(session: Session) -> Vec<(&'static str, String)> {
    let mut fields = vec![
        ("Agent", session.agent),
        ("Place", session.place),
        ("Directory", session.directory),
    ];
    fields.extend(session.name.map(|name| ("Name", name)));
    fields.extend(session.label.map(|label| ("Label", label)));
    fields
}

/// `agent.register`: the session, with the id it got.
///
/// # Errors
///
/// [`serde_json::Error`] when `output` is not a session.
pub fn register(output: &Value) -> Result<View, serde_json::Error> {
    let session: Session = serde_json::from_value(output.clone())?;
    let said = format!("Registered session {}.", session.id);
    Ok(View::new().paragraph(said).fields(fields_of(session)))
}

/// `agent.list`: a table of the sessions, each directory last so that no
/// column is padded to its length, or that there are none.
///
/// # Errors
///
/// [`serde_json::Error`] when `output` is not a list of sessions.
pub fn list(output: &Value) -> Result<View, serde_json::Error> {
    #[derive(Deserialize)]
    struct Listed {
        sessions: Vec<Session>,
    }
    let Listed { sessions } = serde_json::from_value(output.clone())?;
    let or_dash = |value: Option<String>| value.unwrap_or_else(|| "-".to_string());
    Ok(View::new().table(
        [
            "ID",
            "Agent",
            "Place",
            "State",
            "Activity",
            "Name",
            "Label",
            "Directory",
        ]
        .map(String::from)
        .to_vec(),
        sessions
            .into_iter()
            .map(|session| {
                vec![
                    session.id,
                    session.agent,
                    session.place,
                    session.state,
                    session.activity,
                    or_dash(session.name),
                    or_dash(session.label),
                    session.directory,
                ]
            })
            .collect(),
        Some("No agent sessions.".to_string()),
    ))
}

/// `agent.focus`: which session came to the front, or how to attach to it.
///
/// # Errors
///
/// [`serde_json::Error`] when `output` is not a session.
pub fn focus(output: &Value) -> Result<View, serde_json::Error> {
    #[derive(Deserialize)]
    struct Focused {
        #[serde(flatten)]
        session: Session,
        command: Option<String>,
    }
    let Focused { session, command } = serde_json::from_value(output.clone())?;
    Ok(View::new().paragraph(match command {
        Some(command) => format!(
            "Session {} runs without a window. Attach to it with: {command}",
            session.id
        ),
        // docs/specs/agents/editors.md#showing-a-session: the command of the
        // user's that ran only asks, and nothing says what the editor did.
        None if session.place == Editor::NAME => {
            format!("The editor was asked to show session {}.", session.id)
        }
        None => format!("Session {} is in front.", session.id),
    }))
}

/// `agent.unregister`: which session is off the list.
///
/// # Errors
///
/// [`serde_json::Error`] when `output` is not a session.
pub fn unregister(output: &Value) -> Result<View, serde_json::Error> {
    let session: Session = serde_json::from_value(output.clone())?;
    Ok(View::new().paragraph(format!("Session {} is off the list.", session.id)))
}

/// `agent.stop`: whether the session was ended, had ended before, or nobody
/// can say.
///
/// # Errors
///
/// [`serde_json::Error`] when `output` is not a stopped session.
pub fn stop(output: &Value) -> Result<View, serde_json::Error> {
    #[derive(Deserialize)]
    struct Stopped {
        #[serde(flatten)]
        session: Session,
        stopped: bool,
    }
    let Stopped { session, stopped } = serde_json::from_value(output.clone())?;
    Ok(View::new().paragraph(if stopped {
        format!("Stopped session {}.", session.id)
    } else if session.state == "unknown" {
        format!("The record of session {} is removed.", session.id)
    } else {
        format!(
            "Session {} had already ended: its record is removed.",
            session.id
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_host::view::NoSpell;
    use serde_json::json;

    fn session() -> Value {
        json!({
            "id": "the-id", "agent": "claude", "place": "tmux", "directory": "/work",
            "name": "Fixer", "label": null, "state": "alive", "activity": "busy",
            "started_at": "2026-12-24T10:00:00Z"
        })
    }

    #[test]
    fn a_launch_says_whether_it_started_the_session() {
        let text = |started: bool| {
            launch(&json!({ "session": session(), "started": started }))
                .unwrap()
                .text(&NoSpell)
        };
        let started = text(true);
        assert!(started.starts_with("Started session the-id."), "{started}");
        assert!(
            started.contains("/work") && started.contains("Fixer"),
            "{started}"
        );
        assert!(!started.contains("Label"), "{started}");
        // The running session may be another agent's, and in another place,
        // than the launch asked for.
        let running = text(false);
        for shown in ["nothing was started", "Agent: claude", "Place: tmux"] {
            assert!(running.contains(shown), "{running}");
        }
    }

    #[test]
    fn a_list_is_a_table_or_says_that_it_is_empty() {
        let view = list(&json!({ "sessions": [session()] })).unwrap();
        assert!(matches!(
            view.blocks.as_slice(),
            [rdm_host::Block::Table { rows, .. }]
                if rows == &[vec!["the-id", "claude", "tmux", "alive", "busy", "Fixer", "-", "/work"]]
        ));
        let empty = list(&json!({ "sessions": [] })).unwrap();
        assert_eq!(empty.text(&NoSpell), "No agent sessions.\n");
    }

    #[test]
    fn a_registration_shows_the_id_the_session_got() {
        assert_eq!(
            register(&session()).unwrap().text(&NoSpell),
            "Registered session the-id.\n\n\
             Agent: claude\nPlace: tmux\nDirectory: /work\nName: Fixer\n"
        );
    }

    #[test]
    fn focus_stop_and_unregister_name_the_session() {
        assert_eq!(
            focus(&session()).unwrap().text(&NoSpell),
            "Session the-id is in front.\n"
        );
        let text = |stopped: bool| {
            let mut output = session();
            output["stopped"] = json!(stopped);
            stop(&output).unwrap().text(&NoSpell)
        };
        assert_eq!(text(true), "Stopped session the-id.\n");
        assert!(text(false).contains("already ended"));

        let mut background = session();
        background["command"] = json!("agent attach 1");
        let said = focus(&background).unwrap().text(&NoSpell);
        assert!(said.contains("agent attach 1") && !said.contains("in front"));

        let mut hosted = session();
        hosted["place"] = json!("editor");
        assert_eq!(
            focus(&hosted).unwrap().text(&NoSpell),
            "The editor was asked to show session the-id.\n"
        );
        assert_eq!(
            unregister(&hosted).unwrap().text(&NoSpell),
            "Session the-id is off the list.\n"
        );

        let mut unconfirmed = session();
        unconfirmed["stopped"] = json!(false);
        unconfirmed["state"] = json!("unknown");
        assert_eq!(
            stop(&unconfirmed).unwrap().text(&NoSpell),
            "The record of session the-id is removed.\n"
        );
    }

    #[test]
    fn another_shape_is_an_error() {
        for view in [launch, list, focus, stop, register, unregister] {
            assert!(view(&json!({ "id": 1 })).is_err());
        }
    }
}
