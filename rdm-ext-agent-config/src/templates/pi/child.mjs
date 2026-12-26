// The side of the extension that runs inside an agent's own pi process.
import {validateSchema} from './json-schema.mjs';
import {createRelease, held} from './processes.mjs';
import {tellSessions} from './sessions.mjs';
import {registerSkills} from './skills.mjs';

/** The tool an agent gives its answer with. */
export const ANSWER_TOOL = 'StructuredOutput';

/** How many answers an agent may give before it has failed. */
export const ATTEMPTS = 3;

/** The answer tool's name, also with a prefix such as `mcp__pi__`. */
const ANSWER_NAME = new RegExp(`(^|[^A-Za-z0-9])${ANSWER_TOOL}$`);

/**
 * Follows an agent that owes an answer, and counts the wrong ones. The answer
 * tool cannot count them, because pi refuses most of them before it runs the
 * tool: arguments that do not fit the schema, a call that was cut off, a wrong
 * name for the tool. pi then asks the model again, as often as it takes. So the
 * agent's own process follows the agent to stop pi, and the process that runs
 * the agent follows it to get the answer.
 *
 * The returned function takes each turn of pi, which is one message of the
 * model with the results of its tool calls, and nothing when pi has settled
 * without an answer. It returns whether the agent is `over`, and the `answer`
 * or the `problem` with it.
 */
export function followAnswers() {
  let wrong = 0;
  return turn => {
    // Of several calls in one message, the last is what the agent meant.
    const call = turn?.toolResults.filter(({toolName}) => ANSWER_NAME.test(toolName)).at(-1);
    if (turn && !call) return {over: false};
    if (call && !call.isError) return {over: true, answer: call.details.answer};
    // pi repeats the arguments after the first paragraph of its message.
    const problem = call ? call.content[0].text.split('\n\n')[0] : `you did not call ${ANSWER_TOOL}`;
    return {over: ++wrong >= ATTEMPTS, problem};
  };
}

/**
 * Registers what `runAgent` configured for this agent: the answer tool, when it
 * asked for an answer of a given shape, rdm's skills, when the agent is a role,
 * shell commands whose processes `stopAgent` can find, and word of the sessions
 * in which the agent runs.
 */
export function registerAgent(pi, {schema, hold, role}) {
  tellSessions(pi);
  if (role) registerSkills(pi);
  if (schema) {
    const follow = followAnswers();
    pi.on('turn_end', (turn, ctx) => {
      const {over, problem} = follow(turn);
      // pi stops by itself only after a message that did nothing but answer.
      if (over && (problem || turn.toolResults.length > 1)) ctx.abort();
    });
    pi.on('agent_settled', () => {follow();});
    pi.registerTool({
      name: ANSWER_TOOL,
      label: ANSWER_TOOL,
      description: 'Give your final answer. Call this once, as your last action: its arguments are the answer.',
      parameters: schema,
      async execute(_id, answer) {
        validateSchema(answer, schema);
        return {content: [{type: 'text', text: 'Recorded.'}], details: {answer}, terminate: true};
      },
    });
  }
  const release = createRelease(hold);
  pi.on('tool_call', event => {
    if (event.toolName === 'bash') event.input.command = held(event.input.command, hold);
  });
  pi.on('tool_execution_end', async event => {
    if (event.toolName === 'bash') await release();
  });
}
