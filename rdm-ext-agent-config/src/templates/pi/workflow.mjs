// The `Workflow` tool: runs rdm's workflow scripts, written for Claude Code, in pi.
import {readdirSync} from 'node:fs';
import {mkdtemp, readFile, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {ConfigurationError, requireModel, runAgent} from './agent.mjs';

const WORKFLOWS = fileURLToPath(new URL('workflows/', import.meta.url));
const MAX_AGENTS = 8;
const MINUTE_MS = 60_000;
const AGENT_LIMIT_MS = 8 * 60 * MINUTE_MS;
/** Sets the time limit of each agent, in minutes; 0 removes it. */
const LIMIT_VARIABLE = 'RDM_PI_WORKFLOW_AGENT_TIMEOUT_MINUTES';
/** Node's longest timer, 2^31 - 1 ms, in whole minutes. */
const LONGEST_LIMIT = 35_791;
/** The `agent()` options this host gives a meaning to. */
const AGENT_OPTIONS = new Set(['label', 'phase', 'schema', 'model', 'effort']);
/** Agents limit the size of a tool result, so a longer one is only written to a file. */
const INLINE_BYTES = 48 * 1024;
const PROGRESS_LINES = 20;

const AsyncFunction = (async () => {}).constructor;

/** The time limit of each agent in ms, or undefined for none. */
function agentLimit() {
  const text = process.env[LIMIT_VARIABLE];
  if (!text) return AGENT_LIMIT_MS;
  const minutes = Number(text);
  if (!text.trim() || !(minutes >= 0 && minutes <= LONGEST_LIMIT)) {
    throw new ConfigurationError(`${LIMIT_VARIABLE} is '${text}', which is not a number of minutes from 0 to ${LONGEST_LIMIT}`);
  }
  return minutes === 0 ? undefined : minutes * MINUTE_MS;
}

async function compile(name) {
  const names = workflowNames();
  if (!names.includes(name)) throw new Error(`there is no workflow '${name}'. The workflows are: ${names.join(', ')}`);
  const script = await readFile(join(WORKFLOWS, `${name}.js`), 'utf8');
  // The body of a workflow is run as a function, where `export` is not allowed.
  const body = script.replace(/^export (?=const meta\b)/m, '');
  return new AsyncFunction('agent', 'parallel', 'pipeline', 'phase', 'log', 'args', 'budget', body);
}

function workflowNames() {
  return readdirSync(WORKFLOWS).filter(file => file.endsWith('.js')).map(file => file.slice(0, -3)).sort();
}

/** Runs all thunks at once and keeps their order; one that fails gives null. */
function parallel(thunks) {
  return Promise.all(thunks.map(async thunk => {
    try {return await thunk();}
    catch {return null;}
  }));
}

/** Runs each item through all stages by itself; one whose stage fails gives null. */
function pipeline(items, ...stages) {
  return parallel(items.map((item, index) => async () => {
    let value = item;
    for (const stage of stages) value = await stage(value, item, index);
    return value;
  }));
}

/** Writes the result to a file, and returns what the model gets to read. */
async function report(name, value) {
  const file = join(await mkdtemp(join(tmpdir(), 'rdm-workflow-')), `${name}.json`);
  const json = JSON.stringify(value ?? null);
  await writeFile(file, json);
  const texts = Buffer.byteLength(json) <= INLINE_BYTES ? [json, `The same JSON is in ${file}`] : [
    ...['outcome', 'summary', 'reason'].filter(key => value[key] != null)
      .map(key => `${key}: ${typeof value[key] === 'string' ? value[key] : JSON.stringify(value[key])}`),
    `The result is too long to show here. It is the JSON in ${file}`,
  ];
  return {file, content: texts.map(text => ({type: 'text', text}))};
}

/**
 * The definition of pi's `Workflow` tool.
 *
 * A call runs a script with the functions Claude Code gives it. An `agent()`
 * that fails rejects, and the script decides what follows. When an agent could
 * not run as asked, or the call is cancelled, the whole call fails whatever the
 * script returns.
 *
 * @param {object} [options]
 * @param {AbortSignal} [options.signal] cancels every call, besides the signal pi passes for each
 * @param {number} [options.maxAgents] how many agents run at once; the rest wait
 * @param {number} [options.agentTimeoutMs] the time limit of each agent, in place of the user's setting
 * @param {string[]} [options.command] starts pi; by default the pi this runs in
 */
export function createWorkflowTool({signal: sessionSignal, maxAgents = MAX_AGENTS, agentTimeoutMs, command} = {}) {
  return {
    name: 'Workflow',
    label: 'Workflow',
    description: 'Run one of rdm\'s workflow scripts, which start agents of their own, and return its result as JSON. '
      + `A call can take hours. The workflows are: ${workflowNames().join(', ')}.`,
    promptSnippet: 'Run one of rdm\'s workflow scripts',
    parameters: {
      type: 'object',
      properties: {
        name: {type: 'string', description: 'The workflow, for example rdm-wf-estimate'},
        args: {description: 'The value the script gets as `args`, usually an object'},
      },
      required: ['name'],
    },
    async execute(_id, {name, args}, callSignal, onUpdate, ctx) {
      const timeoutMs = agentTimeoutMs ?? agentLimit();
      const script = await compile(name);
      const agents = [];
      const lines = [];
      const progress = line => {
        lines.push(line);
        onUpdate?.({content: [{type: 'text', text: lines.slice(-PROGRESS_LINES).join('\n')}], details: {agents}});
      };

      // Ends the run: no agent starts from here on, and those running are stopped.
      const run = new AbortController();
      let fault;
      const fail = error => {
        fault ??= error;
        run.abort();
        return fault;
      };
      const cancel = () => fail(new Error(`the workflow '${name}' was cancelled`));
      const signals = [callSignal, sessionSignal].filter(Boolean);
      for (const signal of signals) signal.addEventListener('abort', cancel);
      if (signals.some(({aborted}) => aborted)) cancel();

      let active = 0;
      const waiting = [];
      const slot = async () => {
        if (active < maxAgents) active++;
        else await new Promise(resolve => {waiting.push(resolve);}); // Takes over the slot of the one that ended.
      };
      const release = () => {
        const next = waiting.shift();
        if (next) next();
        else active--;
      };

      const models = new Map();
      const offered = model => {
        if (!models.has(model)) models.set(model, requireModel(ctx.modelRegistry, model, run.signal));
        return models.get(model);
      };

      let currentPhase;
      const start = async (prompt, options) => {
        if (fault) throw fault;
        const unsupported = Object.keys(options).filter(key => options[key] !== undefined && !AGENT_OPTIONS.has(key));
        const entry = {label: options.label ?? `agent ${agents.length + 1}`, phase: options.phase ?? currentPhase};
        agents.push(entry);
        if (unsupported.length) {
          throw new ConfigurationError(`agent '${entry.label}': pi's Workflow tool does not support the option '${unsupported.join("', '")}'`);
        }
        const model = options.model ?? (ctx.model && `${ctx.model.provider}/${ctx.model.id}`);
        if (!model) throw new ConfigurationError(`agent '${entry.label}': the session has no model`);
        if (options.model !== undefined) await offered(model);
        const thinking = options.effort ?? ctx.thinkingLevel;
        await slot();
        const started = Date.now();
        try {
          if (fault) throw fault;
          Object.assign(entry, {model, thinking});
          progress(`${entry.label}: started`);
          return await runAgent({
            prompt, label: entry.label, model, thinking, schema: options.schema,
            tools: ['bash'], cwd: ctx.cwd, sessionId: ctx.sessionManager.getSessionId(), trusted: ctx.isProjectTrusted(),
            signal: run.signal, timeoutMs, timeoutHelp: `${LIMIT_VARIABLE} sets the limit in minutes, and 0 removes it`,
            command, onStderr: text => {entry.stderr = text;},
          });
        } finally {
          entry.seconds = Math.round((Date.now() - started) / 1000);
          release();
        }
      };
      const calls = new Set();
      const agent = (prompt, options = {}) => {
        const call = start(prompt, options).catch(error => {
          throw error instanceof ConfigurationError ? fail(error) : error;
        });
        calls.add(call);
        call.then(() => progress(`${options.label ?? 'agent'}: answered`), error => {
          if (error !== fault) progress(error.message);
        });
        return call;
      };
      const phase = title => {
        currentPhase = title;
        progress(`phase: ${title}`);
      };

      let value, thrown;
      try {
        value = await script(agent, parallel, pipeline, phase, message => progress(String(message)), args,
          {total: null, spent: () => 0, remaining: () => Infinity});
      } catch (error) {
        thrown = {error};
      }
      // The script may have ended without waiting for all of its agents.
      run.abort();
      await Promise.allSettled(calls);
      for (const signal of signals) signal.removeEventListener('abort', cancel);
      if (fault) throw fault;
      if (thrown) throw thrown.error;
      const {file, content} = await report(name, value);
      return {content, details: {file, agents}};
    },
  };
}
