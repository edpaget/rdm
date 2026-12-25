// The `Skill` tool, and rdm's skills for pi in place of those for Codex.
import {existsSync, readdirSync, readFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {INLINE_BYTES} from './output.mjs';

/** The skills that were installed together with this extension. */
const INSTALLED = fileURLToPath(new URL('../../skills/', import.meta.url));
/** What a skill may be called, and so what becomes part of a path. */
const NAME = /^[a-z0-9-]+$/;
/** pi reads this directory too, and there rdm installs its skills for Codex. */
const CODEX = /[\\/]\.agents[\\/]skills[\\/]/;
/** The room for arguments in each part of a long skill. */
const ARGUMENT_BYTES = 2048;

const bytes = text => Buffer.byteLength(text);

/** The skills pi offers, each name with the path of its file. */
function offered(pi) {
  return new Map(pi.getCommands().filter(({source}) => source === 'skill')
    .map(({name, sourceInfo}) => [name.slice('skill:'.length), sourceInfo.path]));
}

/**
 * The file of the installation's own skill `name`, when it takes the place of
 * `choice`, the file that pi has for that name, if any. A version that the user
 * put into `.pi/skills` stays.
 *
 * https://github.com/edpaget/rdm/blob/main/docs/specs/lane/pi.md#which-copy-of-a-skill-runs
 * This decides which copy runs.
 */
function replacement(name, choice) {
  if (!NAME.test(name) || (choice && !CODEX.test(choice))) return undefined;
  const file = join(INSTALLED, name, 'SKILL.md');
  return existsSync(file) ? file : undefined;
}

/** The parts of a skill's file: its frontmatter and its body. */
function read(file) {
  const [, frontmatter = '', body] = /^\uFEFF?(?:---\r?\n([\s\S]*?)\r?\n---)?([\s\S]*)$/.exec(readFileSync(file, 'utf8'));
  return {frontmatter, body: body.trim()};
}

/** The instructions of a skill, written as pi itself gives them to the model. */
function framed(name, file, body) {
  return `<skill name="${name}" location="${file}">\nReferences are relative to ${dirname(file)}.\n\n${body}\n</skill>`;
}

const withArguments = (text, args) => args?.trim() ? `${text}\n\n${args.trim()}` : text;

/** Which part this is, for a skill that has several. */
function position(part, count) {
  const here = `This is part ${part} of ${count} of the skill.`;
  return part === count ? `${here} It is the last one.`
    : `${here} Call \`Skill\` again with the same \`skill\` and \`args\` and with \`part: ${part + 1}\`, `
      + 'and act only when you have read all parts.';
}

/** Cuts `text` at ends of lines into parts of at most `room` bytes. */
function cut(text, room) {
  const parts = [''];
  // A line, or a piece of one that would not fit into any part.
  for (const piece of text.match(/[^\n]{0,8000}\n|[^\n]{1,8000}/gu) ?? []) {
    if (bytes(parts.at(-1)) + bytes(piece) > room) parts.push('');
    parts[parts.length - 1] += piece;
  }
  return parts;
}

/**
 * Registers the `Skill` tool, and puts the installation's own skills in the
 * place of Codex's in what the user types and in the list that the model sees.
 */
export function registerSkills(pi) {
  pi.registerTool({
    name: 'Skill',
    label: 'Skill',
    description: 'Load the instructions of a skill, together with the arguments for it, and then follow them. Use this '
      + 'instead of reading the file of the skill: a long one comes in parts.',
    promptSnippet: 'Load the instructions of a skill',
    parameters: {
      type: 'object',
      properties: {
        skill: {type: 'string', description: 'The name of the skill, for example rdm-revise'},
        args: {type: 'string', description: 'The arguments for the skill, as a user would type them after its name'},
        part: {type: 'integer', minimum: 1, description: 'Which part of a long skill; the first by default'},
      },
      required: ['skill'],
    },
    async execute(_id, {skill: name, args, part = 1}) {
      const skills = offered(pi);
      const file = replacement(name, skills.get(name)) ?? skills.get(name);
      if (!file) {
        const installed = existsSync(INSTALLED) ? readdirSync(INSTALLED) : [];
        const names = [...new Set([...skills.keys(), ...installed.filter(entry => replacement(entry))])].sort();
        throw new Error(`there is no skill '${name}'. The skills are: ${names.join(', ')}`);
      }
      const {body} = read(file);
      // The cuts must not depend on the arguments: a model that leaves them
      // out for a later part would otherwise miss some of the text.
      const parts = cut(body, INLINE_BYTES - ARGUMENT_BYTES - bytes(framed(name, file, '')) - bytes(position(998, 999)));
      if (part > parts.length) throw new Error(`the skill '${name}' has no part ${part}: it has ${parts.length}`);
      const texts = [withArguments(framed(name, file, parts[part - 1]), args)];
      if (parts.length > 1) texts.push(position(part, parts.length));
      if (bytes(texts.join('')) > INLINE_BYTES) {
        throw new Error(`the arguments for the skill '${name}' are too long: write them to a file, and give its path`);
      }
      return {
        content: texts.map(text => ({type: 'text', text})),
        // pi stores these with the session. `compaction.mjs` reads them there.
        details: {skill: name, args, file, part, parts: parts.length},
      };
    },
  });

  // A typed `/skill:<name>`, before pi puts its own choice there.
  pi.on('input', ({text}) => {
    const [, name, args] = /^\/skill:([^ ]+)(?: ([\s\S]*))?$/.exec(text) ?? [];
    const file = name && replacement(name, offered(pi).get(name));
    if (file) return {action: 'transform', text: withArguments(framed(name, file, read(file).body), args)};
  });

  pi.on('before_agent_start', ({systemPromptOptions: options}) => {
    options.skills = options.skills.map(skill => {
      const filePath = replacement(skill.name, skill.filePath);
      if (!filePath) return skill;
      const [, description = skill.description] = /^description: (.*)$/m.exec(read(filePath).frontmatter) ?? [];
      return {...skill, description, filePath, baseDir: dirname(filePath)};
    });
  });
}
