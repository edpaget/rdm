// rdm's extension for pi: the tools `Workflow`, `Agent` and `Skill`, and
// its side of each agent's process.
import {readFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {AGENT_VARIABLE} from './agent.mjs';
import {registerAgent} from './child.mjs';
import {restoreSkills} from './compaction.mjs';
import {createAgentTool} from './role.mjs';
import {keepSessions} from './sessions.mjs';
import {registerSkills} from './skills.mjs';
import {keepUndelivered} from './undelivered.mjs';
import {createWorkflowTool} from './workflow.mjs';

const SELF = fileURLToPath(import.meta.url);

/**
 * What the copies of this extension in one pi share. A user's copy and a
 * project's both load, each with its own modules, and two tools of one name
 * keep pi from starting: only the first copy registers.
 */
const SHARED = Symbol.for('rdm.pi-extension');

/** The configuration of the agent this process runs, or undefined in a user's pi. */
function agentConfiguration() {
  const file = process.env[AGENT_VARIABLE];
  // A pi that a command of this agent starts is not this agent.
  delete process.env[AGENT_VARIABLE];
  return file && JSON.parse(readFileSync(file, 'utf8'));
}

export default function rdm(pi) {
  const shared = globalThis[SHARED] ??= {registered: false, agent: agentConfiguration()};
  // In a pi started from Claude Code, rdm would take these for the session of
  // the commands that pi runs, which belong to pi's own.
  delete process.env.CLAUDE_CODE_SESSION_ID;
  delete process.env.CLAUDE_SESSION_ID;
  if (shared.registered || (shared.agent && shared.agent.extension !== SELF)) return;
  shared.registered = true;
  restoreSkills(pi);
  if (shared.agent) {
    registerAgent(pi, shared.agent);
    return;
  }
  const onSession = keepSessions(pi);
  const session = new AbortController();
  const calls = new Set();
  const keep = keepUndelivered(pi);
  for (const create of [createWorkflowTool, createAgentTool]) {
    const tool = keep(create({signal: session.signal, onSession}));
    pi.registerTool({
      ...tool,
      execute(...parameters) {
        const call = tool.execute(...parameters);
        calls.add(call);
        return call.finally(() => calls.delete(call));
      },
    });
  }
  registerSkills(pi);
  pi.on('session_shutdown', async () => {
    session.abort();
    await Promise.allSettled(calls);
    shared.registered = false;
  });
}
