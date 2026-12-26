// Stands in for pi: speaks the part of its RPC protocol that the extension
// uses, and does what `agents.json` says instead of asking a model.
//
// `agents.json` is a list of agents, `{when, turns, ignoresSigterm}`. The one
// whose `when` occurs in the first prompt plays its turns in order, and the
// last one again after that. A turn is one message of the model, as a list of
// steps: `{text}`, `{cut}`, a text cut off at the model's output limit,
// `{answer}`, `{error}`, `{bash}`, `{stderr}`, `{sleep}` (seconds), `{exit}` (a code), `{hang}`, `{start}`, a command that pi itself
// starts, in a process group of its own, as a model provider can,
// `{gather}`, which waits until so many agents have started, and a second more,
// `{acp}`, a prompt to an agent behind pi in the ACP session of that id, and
// `{unstored}`, the same while pi cannot write its session.
// A turn that called a tool is followed by the next one, as in pi, unless it
// only gave an accepted answer. Any other ends the prompt.
//
// Started with the test's directory before pi's own arguments. Records them,
// its working directory, its environment, its prompts, its number of turns and
// how many agents ran when it started under `calls/<pid>/` there.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {appendFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createInterface} from 'node:readline';
import {setTimeout as sleep} from 'node:timers/promises';
import {pathToFileURL} from 'node:url';

const [directory, ...args] = process.argv.slice(2);
const option = name => args[args.indexOf(name) + 1];
const calls = join(directory, 'calls');
const call = join(calls, String(process.pid));
mkdirSync(call, {recursive: true});
writeFileSync(join(call, 'at-once'), String(readdirSync(calls).filter(pid => !existsSync(join(calls, pid, 'settled'))).length));
writeFileSync(join(call, 'args.json'), JSON.stringify(args));
writeFileSync(join(call, 'env.json'), JSON.stringify(process.env));
writeFileSync(join(call, 'cwd'), process.cwd());

// The extension's own side of an agent's process, as pi would load it.
const configuration = JSON.parse(readFileSync(process.env.RDM_PI_AGENT, 'utf8'));
const {registerAgent} = await import(new URL('child.mjs', pathToFileURL(configuration.extension)));
const tools = new Map();
const handlers = new Map();
const send = record => process.stdout.write(`${JSON.stringify(record)}\n`);
let writable = true;
registerAgent({
  registerTool: tool => tools.set(tool.name, tool),
  on: (event, handler) => handlers.set(event, handler),
  appendEntry: (customType, data) => {
    if (!writable) throw new Error('no space left on device');
    send({type: 'entry_appended', entry: {type: 'custom', customType, data}});
  },
}, configuration);

const [, provider, model] = /^(.*?)\/(.*)$/.exec(option('--model'));
const context = {model: {provider, id: model}, sessionManager: {getSessionId: () => option('--session-id')}};
const askAgent = sessionId => handlers.get('before_provider_request')?.({payload: {sessionId, prompt: []}}, context);

const say = message => send({type: 'message_end', message: {role: 'assistant', content: [], stopReason: 'stop', ...message}});

let toolCalls = 0;
let toolResults;
async function useTool(toolName, input, run) {
  const event = {toolName, toolCallId: `tool-${++toolCalls}`, input};
  await handlers.get('tool_call')(event);
  let result, isError = false;
  try {result = await run(event.input);}
  catch (error) {
    result = {content: [{type: 'text', text: error.message}]};
    isError = true;
  }
  await handlers.get('tool_execution_end')(event);
  toolResults.push({...result, toolName, isError});
}

const steps = {
  text: text => say({content: [{type: 'text', text}]}),
  cut: text => say({content: [{type: 'text', text}], stopReason: 'length'}),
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
  start: command => {spawn('sh', ['-c', command], {detached: true, stdio: 'ignore'});},
  stderr: text => {process.stderr.write(text);},
  sleep: seconds => sleep(seconds * 1000),
  gather: async count => {
    while (readdirSync(calls).length < count) await sleep(20);
    await sleep(1000);
  },
  acp: askAgent,
  unstored: async id => {
    writable = false;
    await askAgent(id);
    writable = true;
  },
  exit: code => process.exit(code),
  hang: () => new Promise(() => {}),
};

let agent;
let turns = 0;
async function play(message) {
  appendFileSync(join(call, 'prompts.jsonl'), `${JSON.stringify(message)}\n`);
  agent ??= JSON.parse(readFileSync(join(directory, 'agents.json'), 'utf8')).find(({when}) => message.includes(when));
  if (agent.ignoresSigterm) process.on('SIGTERM', () => {});
  for (let goesOn = true; goesOn;) {
    const turn = agent.turns[Math.min(turns, agent.turns.length - 1)];
    writeFileSync(join(call, 'turns'), String(++turns));
    toolResults = [];
    await handlers.get('context')?.({messages: []}, context);
    for (const step of turn) {
      const [[kind, value]] = Object.entries(step);
      await steps[kind](value);
    }
    goesOn = toolResults.some(({terminate}) => !terminate);
    await handlers.get('turn_end')?.({toolResults}, {abort: () => {goesOn = false;}});
    send({type: 'turn_end', toolResults});
  }
  await handlers.get('agent_settled')?.();
  writeFileSync(join(call, 'settled'), '');
  send({type: 'agent_settled'});
}

const lines = createInterface({input: process.stdin});
lines.on('close', () => {if (!agent?.ignoresSigterm) process.exit(0);});
lines.on('line', line => {
  const {id, type, message} = JSON.parse(line);
  const respond = data => send({type: 'response', id, command: type, success: true, data});
  if (type === 'get_state') {
    respond({model: {provider, id: model}, thinkingLevel: option('--thinking')});
  } else if (type === 'prompt') {
    respond({});
    play(message);
  }
});
setInterval(() => {}, 1 << 30);
