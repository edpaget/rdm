// Ends an agent's pi process together with everything it started.
import {execFile} from 'node:child_process';
import {readdir, readFile, rename, rm, writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as sleep} from 'node:timers/promises';
import {promisify} from 'node:util';

/** How long pi gets to end by itself, and then how long its processes get to be gone. */
const GRACE_MS = 5000;
const POLL_MS = 50;

/**
 * Every live process by id, each with its parent, its process group and its
 * start time. An id is reused after a while; an id together with a start time
 * is not.
 */
async function processTable() {
  // Without a list, `stopAgent` still ends what it can name: pi and its group.
  const processes = await (process.platform === 'linux' ? fromProc() : fromPs()).catch(() => []);
  return new Map(processes.map(entry => [entry.pid, entry]));
}

async function fromProc() {
  const ids = (await readdir('/proc')).filter(name => /^\d+$/.test(name));
  const entries = await Promise.all(ids.map(async id => {
    let stat;
    try {stat = await readFile(`/proc/${id}/stat`, 'utf8');}
    catch {return undefined;} // It ended meanwhile.
    // The second field is the command in parentheses, and may contain both
    // spaces and parentheses. These are the fields after it, from the third.
    const fields = stat.slice(stat.lastIndexOf(')') + 2).split(' ');
    if (fields[0] === 'Z') return undefined;
    return {pid: Number(id), parent: Number(fields[1]), group: Number(fields[2]), started: fields[19]};
  }));
  return entries.filter(Boolean);
}

async function fromPs() {
  const columns = ['pid=', 'ppid=', 'pgid=', 'stat=', 'lstart='].flatMap(name => ['-o', name]);
  const {stdout} = await promisify(execFile)('ps', ['-A', ...columns],
    {env: {...process.env, LC_ALL: 'C'}, maxBuffer: 64 * 1024 * 1024});
  return stdout.split('\n').flatMap(line => {
    const match = /^\s*(\d+)\s+(\d+)\s+(\d+)\s+(\S+)\s+(.+?)\s*$/.exec(line);
    if (!match || match[4].startsWith('Z')) return [];
    return [{pid: Number(match[1]), parent: Number(match[2]), group: Number(match[3]), started: match[5]}];
  });
}

/** The processes below `roots`, at any depth. */
function descendants(table, roots) {
  const found = new Set(roots);
  for (let size = 0; size !== found.size;) {
    size = found.size;
    for (const {pid, parent} of table.values()) if (found.has(parent)) found.add(pid);
  }
  for (const root of roots) found.delete(root);
  return [...found].map(pid => table.get(pid));
}

function send(signal, id) {
  try {process.kill(id, signal);}
  catch {/* It ended meanwhile. */}
}

function groupExists(group) {
  try {process.kill(-group, 0);}
  catch (error) {return error.code !== 'ESRCH';}
  return true;
}

/**
 * Notes that the shell command recorded in `file` has ended. A record whose
 * process group is empty is removed, because the system may give its id to an
 * unrelated process later. Otherwise the record names the processes the
 * command left behind, by which `stopAgent` can tell the group is still theirs.
 */
export async function commandEnded(file) {
  const group = Number(await readFile(file, 'utf8').catch(() => ''));
  if (!group) return;
  const left = groupExists(group)
    ? [...(await processTable()).values()].filter(entry => entry.group === group) : [];
  if (!left.length) return rm(file, {force: true});
  await writeFile(`${file}.new`, JSON.stringify({group, left}));
  await rename(`${file}.new`, file);
}

/** The process groups of the commands recorded in `directory` that still belong to them. */
async function commandGroups(directory, table) {
  const groups = [];
  for (const name of await readdir(directory).catch(() => [])) {
    let record;
    try {record = JSON.parse(await readFile(join(directory, name), 'utf8'));}
    catch {continue;} // Nothing was recorded, or the command has ended since.
    if (typeof record === 'number') groups.push(record); // Its shell had not ended.
    else if (record.left.some(({pid, started}) => table.get(pid)?.started === started)) groups.push(record.group);
  }
  return groups;
}

/**
 * Stops the pi process `child`, the leader of its own process group, and ends
 * every process it started: its descendants, its group, and the groups of the
 * shell commands recorded in the directory `commands`. Resolves when they are
 * gone. pi is asked first, and killed if it has not ended after five seconds.
 */
export async function stopAgent(child, commands) {
  if (!child.pid) return; // It never started.
  const alive = () => child.exitCode === null && child.signalCode === null;
  // Before pi ends: afterwards its descendants have another parent.
  const known = alive() ? descendants(await processTable(), [child.pid]) : [];
  if (alive()) {
    const exit = new Promise(resolve => child.once('exit', resolve));
    const waited = new AbortController();
    child.stdin.end();
    child.kill('SIGTERM');
    await Promise.race([exit, sleep(GRACE_MS, undefined, {signal: waited.signal}).catch(() => {})]);
    waited.abort();
  }
  const groups = new Set([child.pid, ...await commandGroups(commands, await processTable())]);
  for (const group of groups) send('SIGKILL', -group);
  for (const deadline = Date.now() + GRACE_MS; Date.now() < deadline;) {
    const now = await processTable();
    const left = [...now.values()].filter(({pid, group, started}) => groups.has(group)
      || known.some(entry => entry.pid === pid && entry.started === started));
    if (!left.length) return;
    known.push(...descendants(now, left.map(({pid}) => pid)));
    for (const group of groups) send('SIGKILL', -group);
    for (const {pid} of left) send('SIGKILL', pid);
    await sleep(POLL_MS);
  }
}
