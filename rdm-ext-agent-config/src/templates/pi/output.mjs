// What the model gets to read of a result that is too long for one.
import {mkdtemp, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';

/**
 * How many bytes one tool result may have, all of its texts together. Behind
 * ACP, Claude Code shows the model only the first 2 KB of one with more than
 * 50,000 characters.
 */
export const INLINE_BYTES = 48 * 1024;

/** Writes `text` to `<name>.<extension>` in a directory of its own, and returns the path. */
export async function saveOutput(name, extension, text) {
  const file = join(await mkdtemp(join(tmpdir(), 'rdm-output-')), `${name}.${extension}`);
  await writeFile(file, text);
  return file;
}
