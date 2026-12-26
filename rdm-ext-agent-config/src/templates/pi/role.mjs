// The `Agent` tool: starts one role, such as a planner or an implementer, in pi.
import {realpath, stat} from 'node:fs/promises';
import {resolve} from 'node:path';
import {AnswerError, described, failedCall, LONGEST_LIMIT, MINUTE_MS, requireModel, runAgent} from './agent.mjs';
import {INLINE_BYTES, saveOutput} from './output.mjs';

/** How often a running call shows that time passes. */
const TICK_MS = 10_000;
/** How much of a message is shown: the latest one while a role runs, and the start of a final one that went to a file. */
const SHOWN_CHARACTERS = 2000;

/** The start of a text, without half a character at its end. */
const beginning = text => text.slice(0, SHOWN_CHARACTERS).toWellFormed();

/** Node reports a missing `cwd` as if the program were missing. */
async function requireDirectory(path) {
  const found = await stat(path).catch(error => {
    if (error.code === 'ENOENT') throw new Error(`the directory '${path}' does not exist`);
    throw error;
  });
  if (!found.isDirectory()) throw new Error(`'${path}' is not a directory`);
}

/**
 * Whether pi may load the project's own resources for a role in `directory`:
 * what the session decided for its own directory, and undefined elsewhere, which
 * leaves it to what the user has saved. The session's trust says nothing about
 * another checkout, whose branch may be an outside contributor's, with an
 * extension that would run at once.
 *
 * This holds for pi only. With an `acp/` model, the agent behind it, such as
 * Claude Code, loads the settings of the checkout it starts in and runs the
 * hooks in them, whatever pi trusts.
 *
 * https://github.com/edpaget/rdm/blob/main/docs/specs/lane/pi-agents.md#trust
 * This is where a role gets a trust flag or none.
 */
async function trustIn(directory, ctx) {
  return await realpath(directory) === await realpath(ctx.cwd) ? ctx.isProjectTrusted() : undefined;
}

/**
 * The definition of pi's `Agent` tool.
 *
 * A call runs one role to its final message. One that fails is a failed call,
 * whose text names the role and the cause. The details have the end of what the
 * role's pi wrote to stderr.
 *
 * https://github.com/edpaget/rdm/blob/main/docs/specs/lane/pi-agents.md#time-limits
 * A role has a limit only when the call gives one. The user's setting for the
 * agents of a workflow does not reach it.
 *
 * @param {object} [options]
 * @param {AbortSignal} [options.signal] cancels every call, besides the signal pi passes for each
 * @param {string[]} [options.command] starts pi; by default the pi this runs in
 * @param {(id: string) => void} [options.onSession] gets the id of each session an agent runs in, as from `runAgent`
 */
export function createAgentTool({signal: sessionSignal, command, onSession} = {}) {
  return {
    name: 'Agent',
    label: 'Agent',
    description: 'Start one agent in a pi process of its own, wait for it, and return its final message. It has the '
      + 'tools of a pi session but cannot start agents, and it knows only what the prompt says. Calls run one after '
      + 'another, and one can take hours.',
    promptSnippet: 'Start one agent and wait for its final message',
    // pi would run the calls of one message at once, and two roles would edit
    // one worktree.
    executionMode: 'sequential',
    parameters: {
      type: 'object',
      properties: {
        description: {type: 'string', description: 'Names the agent in messages, in 3 to 5 words'},
        prompt: {type: 'string', description: 'What the agent is to do, with everything it needs to know'},
        cwd: {type: 'string', description: 'The directory the agent works in'},
        model: {type: 'string', description: 'The model, <provider>/<id>, as `rdm model resolve --host pi` returns it'},
        effort: {type: 'string', enum: ['low', 'medium', 'high', 'xhigh', 'max']},
        timeout_minutes: {
          type: 'number', exclusiveMinimum: 0, maximum: LONGEST_LIMIT,
          description: 'Ends the agent after this time. Leave it out unless the user asked for a limit',
        },
      },
      required: ['description', 'prompt', 'cwd', 'model', 'effort'],
    },
    async execute(_id, {description: label, prompt, cwd, model, effort, timeout_minutes: minutes}, callSignal, onUpdate, ctx) {
      const signal = AbortSignal.any([callSignal, sessionSignal].filter(Boolean));
      const started = Date.now();
      const details = {label, model, effort};
      let latest = '';
      const show = () => {
        const text = `${label}: running for ${described(Math.max(1000, Date.now() - started))}`;
        onUpdate?.({content: [{type: 'text', text: latest ? `${text}\n${latest}` : text}], details});
      };

      const run = async () => {
        const directory = resolve(ctx.cwd, cwd);
        try {
          await requireDirectory(directory);
          await requireModel(ctx.modelRegistry, model, signal);
        } catch (error) {
          throw new Error(`agent '${label}': ${signal.aborted ? 'cancelled' : error.message}`);
        }
        return runAgent({
          prompt, label, model, thinking: effort, cwd: directory, sessionId: ctx.sessionManager.getSessionId(),
          trusted: await trustIn(directory, ctx), signal, timeoutMs: minutes && minutes * MINUTE_MS, command,
          onStderr: text => {details.stderr = text;},
          onMessage: text => {
            latest = beginning(text);
            show();
          },
          onSession,
        });
      };

      show();
      const ticks = setInterval(show, TICK_MS);
      let text, failure;
      try {
        text = await run();
        if (Buffer.byteLength(text) > INLINE_BYTES) {
          details.file = await saveOutput('final-message', 'md', text);
          text = `The final message is too long to show here. It is in ${details.file}: read it in parts. It begins:\n\n`
            + beginning(text);
        }
      } catch (error) {
        failure = {error};
      } finally {
        clearInterval(ticks);
      }
      details.seconds = Math.round((Date.now() - started) / 1000);
      if (failure) return failedCall(failure.error, !(failure.error instanceof AnswerError), details);
      return {content: [{type: 'text', text}], details};
    },
  };
}
