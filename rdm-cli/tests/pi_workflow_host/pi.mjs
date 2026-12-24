// Stands in for pi: speaks the part of its RPC protocol that the extension
// uses, and does what `agents.json` says instead of asking a model.
//
// `agents.json` is a list of agents, `{when, turns, ignoresSigterm}`. The one
// whose `when` occurs in the first prompt plays its turns, one per prompt and
// the last one again after that. A turn is a list of steps, and ends when they
// are done: `{text}`, `{answer}`, `{error}`, `{bash}`, `{sleep}` (seconds),
// `{exit}` (a code) and `{hang}`.
//
// Started with the test's directory before pi's own arguments. Records them,
// its environment and its prompts under `calls/<pid>/` there.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {appendFileSync, mkdirSync, readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createInterface} from 'node:readline';
import {setTimeout as sleep} from 'node:timers/promises';
import {pathToFileURL} from 'node:url';

const [directory, ...args] = process.argv.slice(2);
const option = name => args[args.indexOf(name) + 1];
const call = join(directory, 'calls', String(process.pid));
mkdirSync(call, {recursive: true});
writeFileSync(join(call, 'args.json'), JSON.stringify(args));
writeFileSync(join(call, 'env.json'), JSON.stringify(process.env));

// The extension's own side of an agent's process, as pi would load it.
const configuration = JSON.parse(readFileSync(process.env.RDM_PI_AGENT, 'utf8'));
const {registerAgent} = await import(new URL('child.mjs', pathToFileURL(configuration.extension)));
const tools = new Map();
const handlers = new Map();
registerAgent({registerTool: tool => tools.set(tool.name, tool), on: (event, handler) => handlers.set(event, handler)},
  configuration);

const send = record => process.stdout.write(`${JSON.stringify(record)}\n`);
const say = message => send({type: 'message_end', message: {role: 'assistant', content: [], stopReason: 'stop', ...message}});

let toolCalls = 0;
async function useTool(toolName, input, run) {
  const event = {toolName, toolCallId: `tool-${++toolCalls}`, input};
  await handlers.get('tool_call')(event);
  const result = await run(event.input);
  await handlers.get('tool_execution_end')(event);
  send({type: 'tool_execution_end', toolCallId: event.toolCallId, toolName, result, isError: false});
}

const steps = {
  text: text => say({content: [{type: 'text', text}]}),
  error: errorMessage => say({stopReason: 'error', errorMessage}),
  answer: async value => {
    await useTool('StructuredOutput', value, input => tools.get('StructuredOutput').execute('id', input));
    say({stopReason: 'toolUse'});
  },
  bash: command => useTool('bash', {command}, async input => {
    // As pi does: the shell leads a process group of its own.
    await once(spawn('sh', ['-c', input.command], {detached: true, stdio: 'ignore'}), 'exit');
    return {};
  }),
  sleep: seconds => sleep(seconds * 1000),
  exit: code => process.exit(code),
  hang: () => new Promise(() => {}),
};

let agent;
let prompts = 0;
async function play(message) {
  appendFileSync(join(call, 'prompts.jsonl'), `${JSON.stringify(message)}\n`);
  agent ??= JSON.parse(readFileSync(join(directory, 'agents.json'), 'utf8')).find(({when}) => message.includes(when));
  if (agent.ignoresSigterm) process.on('SIGTERM', () => {});
  const turn = agent.turns[Math.min(prompts++, agent.turns.length - 1)];
  for (const step of turn) {
    const [[kind, value]] = Object.entries(step);
    await steps[kind](value);
  }
  send({type: 'agent_settled'});
}

const lines = createInterface({input: process.stdin});
lines.on('close', () => {if (!agent?.ignoresSigterm) process.exit(0);});
lines.on('line', line => {
  const {id, type, message} = JSON.parse(line);
  const respond = data => send({type: 'response', id, command: type, success: true, data});
  if (type === 'get_state') {
    const [, provider, model] = /^(.*?)\/(.*)$/.exec(option('--model'));
    respond({model: {provider, id: model}, thinkingLevel: option('--thinking')});
  } else if (type === 'prompt') {
    respond({});
    play(message);
  }
});
setInterval(() => {}, 1 << 30);
