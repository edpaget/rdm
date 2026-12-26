// Names the sessions in which a model was asked to the `rdm run` commands, which
// add them to the record of the run.

/**
 * The provider under which pi-acp-provider offers its models. An agent behind
 * it, such as Claude Code, reads the project's instruction files itself, so pi
 * must not send them as well.
 */
export const ACP_PROVIDER = 'acp';
/** The type of the entries in pi's session that each have the `id` of one. */
export const SESSION_ENTRY = 'rdm-session';
/** Has the ids for rdm, separated by commas. */
const VARIABLE = 'RDM_RUN_SESSION_UUIDS';
/** How many ids it has at most. Linux starts no program with a variable over 128 KiB. */
const MOST = 1000;

/**
 * Calls `note` with the id of each session in which a model is asked, before it
 * is: the ACP session of each prompt, and pi's own when pi asks the model
 * itself.
 *
 * https://github.com/edpaget/rdm/blob/main/docs/specs/lane/pi.md#the-sessions-of-a-run
 * This decides which sessions a run gets. The id of the ACP session is the name
 * of Claude's transcript. Another agent's has none, and neither has pi's own, so
 * that the cost report says that a part of the run was not counted.
 */
function followSessions(pi, note) {
  pi.on('before_provider_request', ({payload}, {model}) => {
    if (model?.provider === ACP_PROVIDER && typeof payload?.sessionId === 'string') note(payload.sessionId);
  });
  // Not every provider offers the event above.
  pi.on('context', (_event, {model, sessionManager}) => {
    if (model?.provider !== ACP_PROVIDER) note(sessionManager.getSessionId());
  });
}

/** Puts an id into pi's session, which also tells it to the process that started this pi. */
function store(pi, id) {
  try {pi.appendEntry(SESSION_ENTRY, {id});}
  catch {/* No work may stop because an id is missing. */}
}

/**
 * For the process of an agent: tells its sessions to the pi that runs it, again
 * with each prompt, in case one gets lost.
 */
export function tellSessions(pi) {
  followSessions(pi, id => store(pi, id));
}

/**
 * For a session of the user: names all its sessions to the commands that pi
 * runs. Returns the function that notes one of an agent.
 *
 * https://github.com/edpaget/rdm/blob/main/docs/specs/lane/pi.md#the-sessions-of-a-run
 * This decides which ids the commands see. pi hands them its environment as it
 * is when they start. The ids are kept in pi's session, over all its branches,
 * because a resumed one goes on with the same run.
 */
export function keepSessions(pi) {
  let ids = [];
  const publish = () => {
    if (ids.length) process.env[VARIABLE] = ids.slice(-MOST).join(',');
    else delete process.env[VARIABLE];
  };
  // What this pi inherited are the sessions of another.
  publish();
  const note = id => {
    if (ids.includes(id)) return;
    ids.push(id);
    publish();
    store(pi, id);
  };
  pi.on('session_start', (_event, {sessionManager}) => {
    ids = [...new Set(sessionManager.getEntries()
      .filter(({type, customType}) => type === 'custom' && customType === SESSION_ENTRY)
      .map(({data}) => data.id))];
    publish();
  });
  followSessions(pi, note);
  return note;
}
