// The side of the extension that runs inside an agent's own pi process.
import {join} from 'node:path';
import {commandEnded} from './processes.mjs';

/** The tool an agent gives its answer with. */
export const ANSWER_TOOL = 'StructuredOutput';

/**
 * The schema the model sees as the tool's parameters: `schema` with nothing
 * required and the first branch of each `anyOf`. pi refuses arguments that do
 * not fit the parameters, so what is missing gets past pi and is reported by
 * `runAgent`, which checks the answer against the schema itself.
 */
function loosened(schema) {
  if (schema.anyOf) return loosened(schema.anyOf[0]);
  const {required, ...rest} = schema;
  if (rest.properties) {
    rest.properties = Object.fromEntries(Object.entries(rest.properties)
      .map(([name, child]) => [name, loosened(child)]));
  }
  if (rest.items) rest.items = loosened(rest.items);
  return rest;
}

/**
 * Registers what `runAgent` configured for this agent: the answer tool, when it
 * asked for an answer of a given shape, and a record of each shell command's
 * process group, which pi makes the shell's own process id.
 */
export function registerAgent(pi, {schema, commands}) {
  if (schema) {
    pi.registerTool({
      name: ANSWER_TOOL,
      label: ANSWER_TOOL,
      description: 'Give your final answer. Call this once, as your last action: its arguments are the answer.',
      parameters: loosened(schema),
      async execute(_id, answer) {
        return {content: [{type: 'text', text: 'Recorded.'}], details: {answer}, terminate: true};
      },
    });
  }
  const files = new Map();
  pi.on('tool_call', event => {
    if (event.toolName !== 'bash') return;
    const file = join(commands, String(files.size + 1));
    files.set(event.toolCallId, file);
    event.input.command = `echo $$ > '${file.replaceAll("'", "'\\''")}'\n${event.input.command}`;
  });
  pi.on('tool_execution_end', async event => {
    const file = files.get(event.toolCallId);
    if (file) await commandEnded(file);
  });
}
