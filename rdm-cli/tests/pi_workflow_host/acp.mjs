// Stands in for pi-acp-provider with Claude Code behind it, in the real pi. It
// does what those two were seen to do with a call of one of pi's tools:
//
// - Each message to pi has one call at most. What the agent asks for while pi
//   runs a tool waits here until pi makes its next request.
// - The agent's own reports of its calls go to pi at once, also while no
//   request is open.
// - The result of a call that the agent has given up on is dropped.
//
// `steps.json` is what the agent does, in order: `{text}` ends its turn, and
// `{name, arguments, until}` is a call. With `until`, it gives up on the call
// when that file exists, writes `gave-up`, and goes on.
import {existsSync, readFileSync, writeFileSync} from 'node:fs';
import {createAssistantMessageEventStream} from '@earendil-works/pi-ai';

const cost = {input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0};
const usage = {input: 0, output: 0, cacheRead: 0, cacheWrite: 0, totalTokens: 0, cost};

export default function (pi) {
  const steps = JSON.parse(readFileSync('steps.json', 'utf8'));
  const waiting = [];
  let report, open, asked = 0;
  const update = fields => report({sessionId: 's', update: fields});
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
      report ??= data => options.onProviderStreamEvent?.(data, model);
      const last = messages.at(-1);
      if (last.role !== 'toolResult') next();
      else if (open.piId === last.toolCallId && !open.over) {
        update({sessionUpdate: 'tool_call_update', toolCallId: open.id, status: 'completed', rawOutput: last.content});
        next();
      }
      const {text, name, piId, arguments: args} = waiting.shift();
      const stopReason = name ? 'toolUse' : 'stop';
      const content = [name ? {type: 'toolCall', id: piId, name, arguments: args} : {type: 'text', text}];
      const stream = createAssistantMessageEventStream();
      stream.push({type: 'done', reason: stopReason, message: {role: 'assistant', content, api: model.api,
        provider: model.provider, model: model.id, usage, stopReason, timestamp: Date.now()}});
      stream.end();
      return stream;
    },
  });
}
