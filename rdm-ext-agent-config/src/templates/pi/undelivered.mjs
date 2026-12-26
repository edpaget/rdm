// Hands a result that the model never received to the same call when it is made
// again.
//
// An agent behind pi, such as Claude Code, can give up on a call because of its
// own time limit or a lost connection. pi is not told, so it runs the call to
// its end, and the result is dropped on the way to the agent.
import {described} from './agent.mjs';
import {ACP_PROVIDER} from './sessions.mjs';

/** For the descriptions of the tools, so that it also holds for a call that no skill asks for. */
const REPEAT = 'If a call comes back as cancelled or timed out although nobody cancelled it, and its text does not begin '
  + 'with `Tool failure`, make it once more with exactly the same parameters: it then returns the result of the first '
  + 'one, or runs again if that one failed.';

/** A text that is the same for values that are equal as JSON, whatever the order of their keys. */
const canonical = value => JSON.stringify(value, (_key, item) => item && typeof item === 'object' && !Array.isArray(item)
  ? Object.fromEntries(Object.entries(item).sort(([a], [b]) => (a < b ? -1 : 1))) : item);

/**
 * An earlier result, for the call that repeats the one which `ended` then. Two
 * calls can have the same result, so it is not changed. The note comes last,
 * because the first text of a workflow's result is its JSON.
 */
function marked(result, ended) {
  const text = 'This is the result of the same call made earlier, which ended '
    + `${described(Math.max(1000, Date.now() - ended))} ago. It had not reached you, so it is given to you now and nothing `
    + 'was started. For a new run, make the call again.';
  return {...result, content: [...result.content, {type: 'text', text}]};
}

/**
 * Follows what becomes of the results of this session's calls, and returns a
 * function that wraps the definition of a tool accordingly.
 *
 * https://github.com/edpaget/rdm/blob/main/docs/specs/lane/pi-agents.md#when-the-agent-behind-pi-gives-up
 * This decides which call gets an earlier result. Neither pi's signal nor its
 * next request, which has the result in any case, shows that the agent has
 * given up. Its own report does: a call that it waits for ends after the
 * request with the result, and one that it gave up on ends before. In doubt a
 * result counts as delivered, and the call runs again.
 */
export function keepUndelivered(pi) {
  /** The latest call with given parameters, until its result has arrived. */
  const calls = new Map();
  /** The calls that the agent has reported, and not yet as ended, by its own ids. */
  const reports = new Map();
  const forget = call => {if (calls.get(call.text) === call) calls.delete(call.text);};
  // The agent's report and pi's call have different ids. pi gets equal calls in
  // the order of their reports, and each has one of its own.
  const pair = text => {
    const call = calls.get(text);
    const report = [...reports.values()].find(entry => entry.text === text && !entry.call);
    if (!call || call.report || !report) return;
    call.report = report;
    report.call = call;
  };

  pi.on('provider_stream_event', ({data}) => {
    const {toolCallId: id, rawInput, status} = data?.update ?? {};
    if (id === undefined) return;
    if (rawInput !== undefined) {
      // The first report of a call can come before its parameters are known.
      const text = canonical(rawInput);
      reports.set(id, Object.assign(reports.get(id) ?? {}, {text}));
      pair(text);
    }
    if (status !== 'completed' && status !== 'failed') return;
    const call = reports.get(id)?.call;
    reports.delete(id);
    if (call?.handed) forget(call);
    else if (call) call.lost = true;
  });
  pi.on('context', ({messages}, {model}) => {
    for (const call of calls.values()) {
      if (!messages.some(({role, toolCallId}) => role === 'toolResult' && toolCallId === call.id)) continue;
      // Without an agent in between, the request itself delivers the result.
      if (call.report && model?.provider === ACP_PROVIDER) call.handed = true;
      else forget(call);
    }
  });
  pi.on('message_end', ({message: {role, stopReason}}) => {
    if (role !== 'assistant' || stopReason === 'toolUse') return;
    // The agent's turn is over. If it failed, the agent did not take what it
    // still waited for. Otherwise it does not report the ends of its calls.
    for (const {call} of reports.values()) {
      if (call && stopReason === 'error') call.lost = true;
      else if (call) forget(call);
    }
    reports.clear();
  });

  return tool => ({
    ...tool,
    description: `${tool.description} ${REPEAT}`,
    async execute(id, parameters, ...rest) {
      const text = canonical(parameters);
      const earlier = calls.get(text);
      if (earlier?.lost) {
        // From here on, the result is on its way to this call.
        Object.assign(earlier, {id, report: undefined, handed: false, lost: false});
        pair(text);
        const result = await earlier.outcome;
        return result.isError ? result : marked(result, earlier.ended);
      }
      const call = {id, text};
      calls.set(text, call);
      pair(text);
      call.outcome = tool.execute(id, parameters, ...rest).finally(() => {call.ended = Date.now();});
      // Whatever made it fail may have passed, so a repeated call tries again.
      call.outcome.then(({isError}) => {if (isError) forget(call);}, () => forget(call));
      return call.outcome;
    },
  });
}
