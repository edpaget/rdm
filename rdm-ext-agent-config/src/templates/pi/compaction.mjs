// Which skills were in use when pi compacted a session, for the model to load
// them again.
//
// Only `index.js` imports this file. pi resolves its own package for an
// extension, but plain Node does not, and it has to load the other modules
// without a pi.
import {parseSkillBlock} from '@earendil-works/pi-coding-agent';

/** The skill that a message of the user starts, if any. pi has put its text there, or `skills.mjs` in the same form. */
function typed({content}) {
  const text = typeof content === 'string' ? content
    : content.map(part => part.type === 'text' ? part.text : '').join('');
  const block = parseSkillBlock(text);
  return block && {skill: block.name, args: block.userMessage};
}

/** The skill that the result of a tool gave the model, if any. Its other parts belong to the same load. */
function loaded({toolName, isError, details}) {
  if (toolName !== 'Skill' || isError || details?.part !== 1 || !details.skill) return undefined;
  return {skill: details.skill, args: details.args?.trim() || undefined};
}

/**
 * The skills in use at the end of `entries`, a branch of the session, in the
 * order in which they were entered.
 *
 * https://github.com/edpaget/rdm/blob/main/docs/specs/lane/pi.md#after-a-compaction
 * This decides which skills are named. No entry says that a skill has ended, so
 * one that is entered again with other arguments ends itself and what it had
 * entered, and a skill that the user types ends all.
 */
function inUse(entries) {
  let skills = [];
  let working = false;
  const enter = entered => {
    const before = skills.findIndex(({skill}) => skill === entered.skill);
    if (before >= 0 && skills[before].args === entered.args) return;
    if (before >= 0) skills = skills.slice(0, before);
    skills.push(entered);
  };
  for (const {type, message} of entries) {
    if (type !== 'message') continue;
    if (message.role === 'user') {
      const skill = typed(message);
      // Behind the result of a tool, the user steered it into running work.
      // After an abort it is not: pi stores a reply for that, `aborted`. When pi
      // was killed as it waited for a reply, there is none, and the skills of
      // the killed work are named too. That costs little, because the model is
      // told to leave out a skill whose work has ended.
      if (skill && !working) skills = [];
      if (skill) enter(skill);
    } else if (message.role === 'toolResult') {
      working = true;
      const skill = loaded(message);
      if (skill) enter(skill);
    } else if (message.role === 'assistant') {
      working = false;
    }
  }
  return skills;
}

function reminder(skills) {
  const list = skills.map((skill, index) => `${index + 1}. ${JSON.stringify(skill)}`).join('\n');
  return 'From rdm\'s pi extension: this conversation was compacted, and the instructions of skills got lost in that. '
    + `These were in use, in the order in which they were entered:\n\n${list}\n\n`
    + 'Before anything else, load them again in this order, with the tool `Skill` (its name can have a prefix, as in '
    + '`mcp__pi__Skill`), exactly these parameters, and every part. Leave one out only if its work has ended, or if its '
    + 'instructions are still in this conversation in full. This is no new start: go on with the work from where it stands.';
}

/**
 * Has each request after a compaction name the skills that were in use at it.
 *
 * https://github.com/edpaget/rdm/blob/main/docs/specs/lane/pi.md#after-a-compaction
 * The message is worked out from the session's entries for every request and
 * never stored, so it is right in a resumed session and on another branch too.
 */
export function restoreSkills(pi) {
  pi.on('context', ({messages}, {sessionManager}) => {
    const branch = sessionManager.getBranch();
    const compaction = branch.findLastIndex(({type}) => type === 'compaction');
    if (compaction < 0) return undefined;
    const skills = inUse(branch.slice(0, compaction));
    if (!skills.length) return undefined;

    // Directly behind what the compaction kept, where it stays in later
    // requests, and where it is never between a tool's call and its result.
    // `messages` has no system messages, which pi stores when tools change.
    const later = new Set(branch.slice(compaction + 1).map(({id}) => id));
    const next = sessionManager.buildSessionProjection().entries
      .filter(({sourceEntry}) => later.has(sourceEntry.id))
      .flatMap(entry => entry.messages)
      .find(({role}) => role !== 'system');
    const found = next
      ? messages.findIndex(({role, timestamp}) => role === next.role && timestamp === next.timestamp) : -1;
    const place = found < 0 ? messages.length : found;
    // pi-acp-provider knows a message by its role, time and content. With a
    // time of its own in each request, the message would reach a running agent
    // again and again.
    const message = {role: 'user', content: [{type: 'text', text: reminder(skills)}], timestamp: 0};
    return {messages: messages.toSpliced(place, 0, message)};
  });
}
