// Runs one agent as its own pi process, over pi's RPC protocol.
import {spawn} from 'node:child_process';
import {existsSync} from 'node:fs';
import {mkdir, mkdtemp, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {basename, join} from 'node:path';
import {StringDecoder} from 'node:string_decoder';
import {fileURLToPath} from 'node:url';
import {ANSWER_TOOL} from './child.mjs';
import {checkSchema, validateSchema} from './json-schema.mjs';
import {stopAgent} from './processes.mjs';

/** Names the configuration of an agent's process, for the extension loaded in it. */
export const AGENT_VARIABLE = 'RDM_PI_AGENT';

/**
 * The provider under which pi-acp-provider offers its models. An agent behind
 * it, such as Claude Code, reads the project's instruction files itself, so pi
 * must not send them as well.
 */
const ACP_PROVIDER = 'acp';

const EXTENSION = fileURLToPath(new URL('index.js', import.meta.url));
const MODEL_LIST_HELP = 'https://github.com/edpaget/rdm/blob/main/docs/pi-support.md#the-model-list';
const REFRESH_MS = 30_000;
/** How many answers an agent may give before it has failed. */
const ATTEMPTS = 3;
/** How much of an agent's stderr is kept: its end, in characters. */
const STDERR_LIMIT = 8192;

/** An agent asked for something this pi, or this extension, cannot give. */
export class ConfigurationError extends Error {}

/**
 * Checks that pi offers exactly the model `name`, `<provider>/<id>`. An unlisted
 * one makes pi refresh its model lists once, because print and RPC sessions do
 * not find the models of an ACP agent by themselves.
 */
export async function requireModel(registry, name, signal) {
  const slash = name.indexOf('/');
  const offered = () => slash > 0 && registry.find(name.slice(0, slash), name.slice(slash + 1));
  if (offered()) return;
  const limit = AbortSignal.any([AbortSignal.timeout(REFRESH_MS), ...signal ? [signal] : []]);
  const over = new Promise(resolve => {limit.addEventListener('abort', resolve, {once: true});});
  // A provider that cannot be asked is not an error of its own: the model is
  // then still unlisted.
  await Promise.race([registry.refresh({signal: limit}), over]).catch(() => {});
  if (offered()) return;
  throw new ConfigurationError(`pi does not offer the model '${name}'. Models are named <provider>/<id>, `
    + `as \`pi --list-models\` prints them. If it should be there, see ${MODEL_LIST_HELP}`);
}

/** How to start the pi that is running this code, as pi's own subagent example does. */
function runningPi() {
  const script = process.argv[1];
  // A pi compiled with Bun reports a path inside its own binary.
  if (script && !script.startsWith('/$bunfs/root/') && existsSync(script)) return [process.execPath, script];
  return /^(node|bun)$/.test(basename(process.execPath)) ? ['pi'] : [process.execPath];
}

/** The connection to one pi process in RPC mode. */
class Connection {
  #child;
  #replies = new Map();
  #requests = 0;
  #turn;
  stderr = '';
  /** Rejects when the process can no longer answer. */
  lost;

  constructor(child) {
    this.#child = child;
    const output = new StringDecoder('utf8');
    let rest = '';
    child.stdout.on('data', bytes => {
      const text = output.write(bytes);
      if (!text.includes('\n')) {
        rest += text;
        return;
      }
      // Only LF ends a record: JSON strings may contain the other line
      // separators, on which readline splits too.
      const lines = (rest + text).split('\n');
      rest = lines.pop();
      for (const line of lines) {
        let record;
        try {record = JSON.parse(line);}
        catch {continue;} // Not from pi: an extension wrote to stdout.
        this.#receive(record);
      }
    });
    const errors = new StringDecoder('utf8');
    child.stderr.on('data', bytes => {this.stderr = (this.stderr + errors.write(bytes)).slice(-STDERR_LIMIT);});
    child.stdin.on('error', () => {}); // The process has ended, which `exit` reports.
    this.lost = new Promise((_, reject) => {
      child.on('error', error => reject(new Error(`pi could not be started: ${error.message}`)));
      child.on('exit', (code, signal) => {
        const ended = () => reject(new Error(`pi ended before the agent had finished (${signal ?? `exit code ${code}`})`));
        // What it wrote before it ended may still be on its way. A process it
        // left behind can hold the pipe open, so this does not wait for long.
        child.on('close', ended);
        setTimeout(ended, 500).unref();
      });
    });
    this.lost.catch(() => {});
  }

  #send(record) {
    this.#child.stdin.write(`${JSON.stringify(record)}\n`);
  }

  #receive(record) {
    switch (record?.type) {
      case 'response':
        this.#replies.get(record.id)?.(record);
        this.#replies.delete(record.id);
        break;
      case 'extension_ui_request':
        // Nobody is there to answer another extension's question.
        this.#send({type: 'extension_ui_response', id: record.id, cancelled: true});
        break;
      case 'tool_execution_end':
        if (this.#turn && record.toolName === ANSWER_TOOL && !record.isError) {
          this.#turn.answer = record.result?.details?.answer;
          this.#turn.answered = true;
        }
        break;
      case 'message_end':
        if (this.#turn && record.message?.role === 'assistant') this.#turn.last = record.message;
        break;
      case 'agent_settled':
        this.#turn?.settle(this.#turn);
        break;
    }
  }

  /** Sends a command and resolves with its data; a refused command rejects. */
  async request(command) {
    const id = String(++this.#requests);
    const reply = await new Promise(resolve => {
      this.#replies.set(id, resolve);
      this.#send({id, ...command});
    });
    if (!reply.success) throw new Error(`pi refused the command '${command.type}': ${reply.error}`);
    return reply.data;
  }

  /**
   * Sends a prompt and resolves when pi has settled, with the last assistant
   * message and what the answer tool was called with, if it was.
   */
  async prompt(message) {
    const settled = new Promise(settle => {this.#turn = {settle, answered: false};});
    const {disposition} = await this.request({type: 'prompt', message}) ?? {};
    if (disposition === 'handled') throw new Error('an extension of pi took the prompt, so no agent ran');
    const turn = await settled;
    if (!turn.last) throw new Error('the model gave no reply');
    const {stopReason, errorMessage} = turn.last;
    if (stopReason === 'error' || stopReason === 'aborted') {
      throw new Error(`the model's reply ended with '${stopReason}'${errorMessage ? `: ${errorMessage}` : ''}`);
    }
    return turn;
  }
}

function instructions(schema) {
  return `\n\n---\nGive your result by calling the tool \`${ANSWER_TOOL}\` once, as your last action. Its name may have `
    + 'a prefix, such as `mcp__pi__`. Only the arguments of that call are read, not your text. They must match this '
    + `JSON Schema:\n${JSON.stringify(schema)}`;
}

function described(ms) {
  const [amount, unit] = [[3_600_000, 'hour'], [60_000, 'minute'], [1000, 'second']]
    .map(([length, name]) => [ms / length, name]).find(([count]) => count >= 1) ?? [ms, 'millisecond'];
  const count = Number(amount.toFixed(1));
  return `${count} ${unit}${count === 1 ? '' : 's'}`;
}

/**
 * Runs one agent to its answer in a pi process of its own.
 *
 * With `schema`, the answer is the value the agent gave its answer tool, and it
 * matches the schema: an agent that gives none, or a wrong one, is asked again
 * in the same conversation, up to three answers in all. Without, the answer is
 * the agent's last text.
 *
 * There is no time limit unless the caller passes `timeoutMs`; `timeoutHelp`
 * then says how a user changes it. The limit runs from the start of the process
 * to the accepted answer. `tools` are the pi tools the agent has besides the
 * answer tool.
 *
 * Rejects with the label and the cause when the agent fails, and with a
 * `ConfigurationError` when it could not run as asked. Either way, and on
 * success, the process and everything it started have ended by then.
 *
 * @param {object} options
 * @param {string} options.prompt
 * @param {string} options.label names the agent in messages
 * @param {string} options.model `<provider>/<id>`, as pi names it
 * @param {string} options.thinking the effort, one of pi's thinking levels
 * @param {string[]} options.tools
 * @param {string} options.cwd
 * @param {string} options.sessionId the session the agent's rdm commands belong to
 * @param {boolean} options.trusted whether pi may load the project's own resources
 * @param {object} [options.schema]
 * @param {AbortSignal} [options.signal] cancels the agent
 * @param {number} [options.timeoutMs]
 * @param {string} [options.timeoutHelp]
 * @param {string[]} [options.command] starts pi; by default the pi this runs in
 * @param {(text: string) => void} [options.onStderr] gets the end of the process's stderr
 */
export async function runAgent({prompt, label, model, thinking, tools, cwd, sessionId, trusted,
  schema, signal, timeoutMs, timeoutHelp, command = runningPi(), onStderr}) {
  const failed = (cause, Kind = Error) => new Kind(`agent '${label}': ${cause}`);
  if (schema) {
    try {checkSchema(schema);}
    catch (error) {throw failed(`its schema cannot be used: ${error.message}`, ConfigurationError);}
  }
  if (signal?.aborted) throw failed('cancelled');
  const directory = await mkdtemp(join(tmpdir(), 'rdm-pi-agent-'));
  let child, connection, timer, onAbort;
  try {
    const commands = join(directory, 'commands');
    const configuration = join(directory, 'agent.json');
    await mkdir(commands);
    await writeFile(configuration, JSON.stringify({extension: EXTENSION, commands, schema}));
    const [program, ...first] = command;
    child = spawn(program, [...first, '--mode', 'rpc', '--no-session', '--session-id', sessionId,
      '--model', model, '--thinking', thinking,
      '--no-mcp', '--tools', [...tools, ...schema ? [ANSWER_TOOL] : []].join(','),
      '--no-skills', '--no-prompt-templates', ...model.startsWith(`${ACP_PROVIDER}/`) ? ['--no-context-files'] : [],
      trusted ? '--approve' : '--no-approve', '--extension', EXTENSION],
    {cwd, env: {...process.env, [AGENT_VARIABLE]: configuration}, detached: true, stdio: ['pipe', 'pipe', 'pipe']});
    connection = new Connection(child);

    const stopped = new Promise((_, reject) => {
      onAbort = () => reject(new Error('cancelled'));
      signal?.addEventListener('abort', onAbort, {once: true});
      if (signal?.aborted) onAbort();
      if (timeoutMs !== undefined) {
        timer = setTimeout(() => reject(new Error(`it reached its time limit of ${described(timeoutMs)}`
          + (timeoutHelp ? `. ${timeoutHelp}` : ''))), timeoutMs);
      }
    });
    return await Promise.race([stopped, connection.lost, converse()]);
  } catch (error) {
    throw error instanceof ConfigurationError ? error : failed(error.message);
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener('abort', onAbort);
    if (child) await stopAgent(child, join(directory, 'commands'));
    if (connection?.stderr) onStderr?.(connection.stderr);
    await rm(directory, {recursive: true, force: true});
  }

  async function converse() {
    const state = await connection.request({type: 'get_state'});
    const running = state.model && `${state.model.provider}/${state.model.id}`;
    if (running !== model) {
      throw failed(`pi runs it on ${running ? `'${running}'` : 'no model'}, not on '${model}' as asked`, ConfigurationError);
    }
    if (state.thinkingLevel !== thinking) {
      throw failed(`'${model}' cannot run at effort '${thinking}': pi would run it at '${state.thinkingLevel}'`, ConfigurationError);
    }
    let message = prompt + (schema ? instructions(schema) : '');
    for (let attempt = 1; ; attempt++) {
      const {answer, answered, last} = await connection.prompt(message);
      if (!schema) return last.content.filter(({type}) => type === 'text').map(({text}) => text).join('');
      let problem = `you did not call ${ANSWER_TOOL}`;
      if (answered) {
        try {
          validateSchema(answer, schema);
          return answer;
        } catch (error) {problem = error.message;}
      }
      if (attempt === ATTEMPTS) throw new Error(`it gave no valid answer in ${ATTEMPTS} attempts. The last problem: ${problem}`);
      message = `Your answer was not accepted: ${problem}. Call ${ANSWER_TOOL} again with your complete answer.`;
    }
  }
}
