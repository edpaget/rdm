// Stands in for pi-acp-provider with Claude Code behind it, in the real pi. It
// does what those two were seen to do with a call of one of pi's tools:
//
// - Each message to pi has one call at most. What the agent asks for while pi
//   runs a tool waits here until pi makes its next request.
// - The agent's own reports of its calls go to pi at once, also while no
//   request is open.
// - The result of a call that the agent has given up on is dropped.
// - Before each prompt, pi's hook gets it with the id of the ACP session. A
//   result of a tool is no prompt. The session is a new one when the
//   conversation begins with another message, as after a compaction.
// - pi's summary of a session is written by an agent apart, without the hook.
//
// `steps.json` is what the agent does, in order: `{text}` ends its turn, and
// `{name, arguments, until}` is a call. With `until`, it gives up on the call
// when that file exists, writes `gave-up`, and goes on. The file can also be an
// object, from a part of the first message to the steps, so that a session and
// its agents each have their own. It is read at the first request of a process.
//
// Each ACP session is a line of `sessions.log`, with its `id` and its first
// `message`.
import {randomUUID} from 'node:crypto';
import {appendFileSync, existsSync, readFileSync, writeFileSync} from 'node:fs';
import {createAssistantMessageEventStream} from '@earendil-works/pi-ai';

const cost = {input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0};
const usage = {input: 0, output: 0, cacheRead: 0, cacheWrite: 0, totalTokens: 0, cost};

/** The first message of the conversation. pi's requests begin with a system message. */
function beginning(messages) {
  const {content} = messages.find(({role}) => role === 'user');
  return typeof content === 'string' ? content : content.map(({text}) => text ?? '').join('');
}

function stepsFor(message) {
  const steps = JSON.parse(readFileSync('steps.json', 'utf8'));
  return Array.isArray(steps) ? steps : Object.entries(steps).find(([part]) => message.includes(part))[1];
}

export default function (pi) {
  const waiting = [];
  let steps, session, report, open, asked = 0;
  const update = fields => report({sessionId: session.id, update: fields});
  const next = () => {
    const step = steps.shift();
    if (step.text !== undefined) {
      waiting.push(step);
      return;
    }
    const call = {...step, id: `toolu_${++asked}`, piId: `pi_${asked}`, over: false};
    open = call;
    update({sessionUpdate: 'tool_call', toolCallId: call.id, rawInput: {}, status: 'pending'});
    update({sessionUpdate: 'tool_call_update', toolCallId: call.id, rawInput: call.arguments});
    waiting.push(call);
    if (!call.until) return;
    const poll = setInterval(() => {
      if (!existsSync(call.until)) return;
      clearInterval(poll);
      call.over = true;
      update({sessionUpdate: 'tool_call_update', toolCallId: call.id, status: 'failed', rawOutput: 'timed out'});
      next();
      writeFileSync('gave-up', '');
    }, 20);
  };
  pi.registerProvider('acp', {
    baseUrl: 'none', apiKey: 'none', api: 'scripted-acp',
    models: [{id: 'claude', name: 'claude', reasoning: true, input: ['text'], cost, contextWindow: 200000, maxTokens: 1000}],
    streamSimple(model, {messages}, options) {
      const stream = createAssistantMessageEventStream();
      const answer = ({text, name, piId, arguments: args}) => {
        const stopReason = name ? 'toolUse' : 'stop';
        const content = [name ? {type: 'toolCall', id: piId, name, arguments: args} : {type: 'text', text}];
        stream.push({type: 'done', reason: stopReason, message: {role: 'assistant', content, api: model.api,
          provider: model.provider, model: model.id, usage, stopReason, timestamp: Date.now()}});
        stream.end();
      };
      if (options.cacheRetention === 'none') {
        answer({text: 'Some work was done.'});
        return stream;
      }
      report ??= data => options.onProviderStreamEvent?.(data, model);
      const message = beginning(messages);
      steps ??= stepsFor(message);
      const last = messages.at(-1);
      const work = async () => {
        if (last.role !== 'toolResult') {
          if (session?.message !== message) {
            session = {id: randomUUID(), message};
            appendFileSync('sessions.log', `${JSON.stringify(session)}\n`);
          }
          await options.onPayload?.({sessionId: session.id, prompt: []}, model);
          next();
        } else if (open.piId === last.toolCallId && !open.over) {
          update({sessionUpdate: 'tool_call_update', toolCallId: open.id, status: 'completed', rawOutput: last.content});
          next();
        }
        answer(waiting.shift());
      };
      work();
      return stream;
    },
  });
}
