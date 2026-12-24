// Ends an agent's pi process together with everything it started.
import {execFile} from 'node:child_process';
import {randomUUID} from 'node:crypto';
import {open, readdir, readFile} from 'node:fs/promises';
import {basename, join} from 'node:path';
import {setTimeout as sleep} from 'node:timers/promises';
import {promisify} from 'node:util';

const run = promisify(execFile);

/** How long pi gets to end by itself, and then how long its processes get to be gone. */
const GRACE_MS = 5000;
const POLL_MS = 50;

/**
 * Every live process by id, each with its parent, its process group, its start
 * time and its command line. An id is reused after a while; an id together with
 * a start time is not.
 */
async function processTable() {
  // Without a list, `stopAgent` still ends what it can name: pi and its group.
  const processes = await (process.platform === 'linux' ? fromProc() : fromPs()).catch(() => []);
  return new Map(processes.map(entry => [entry.pid, entry]));
}

async function fromProc() {
  const ids = (await readdir('/proc')).filter(name => /^\d+$/.test(name));
  const entries = await Promise.all(ids.map(async id => {
    let stat, command;
    try {[stat, command] = await Promise.all(['stat', 'cmdline'].map(name => readFile(`/proc/${id}/${name}`, 'utf8')));}
    catch {return undefined;} // It ended meanwhile.
    // The second field is the command in parentheses, and may contain both
    // spaces and parentheses. These are the fields after it, from the third.
    const fields = stat.slice(stat.lastIndexOf(')') + 2).split(' ');
    if (fields[0] === 'Z') return undefined;
    return {pid: Number(id), parent: Number(fields[1]), group: Number(fields[2]), started: fields[19],
      command: command.split('\0').join(' ').trimEnd()};
  }));
  return entries.filter(Boolean);
}

async function fromPs() {
  const columns = ['pid=', 'ppid=', 'pgid=', 'stat=', 'lstart=', 'command='].flatMap(name => ['-o', name]);
  const {stdout} = await run('ps', ['-A', '-ww', ...columns],
    {env: {...process.env, LC_ALL: 'C'}, maxBuffer: 64 * 1024 * 1024});
  return stdout.split('\n').flatMap(line => {
    // The start time is five words, such as `Thu Dec 24 14:49:00 2026`.
    const match = /^\s*(\d+)\s+(\d+)\s+(\d+)\s+(\S+)\s+((?:\S+\s+){4}\S+)\s+(.*?)\s*$/.exec(line);
    if (!match || match[4].startsWith('Z')) return [];
    return [{pid: Number(match[1]), parent: Number(match[2]), group: Number(match[3]), started: match[5],
      command: match[6]}];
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

/**
 * Makes a named pipe in `directory` that this process holds open without
 * reading it. Whoever writes to it without end waits, once it is full, until
 * `close` is called or this process has ended, and then gets SIGPIPE.
 */
export async function createHold(directory) {
  const path = join(directory, `hold-${randomUUID()}`);
  await run('mkfifo', [path]);
  const pipe = await open(path, 'r+');
  return {path, close: () => pipe.close()};
}

/**
 * The shell command `command`, with a process in its process group that stays
 * until `hold` is closed: its holder. The system gives the id of a group to no
 * other as long as a process is in it, so whatever is in the holder's group
 * belongs to the command, also after its shell has ended.
 */
export function held(command, hold) {
  // In a subshell the holder is no job of the command's shell, whose `wait`
  // would never return. The signals are those a command may send its own group.
  // It has to write: macOS tells only one of a pipe's readers that it is closed.
  const pipe = `'${hold.replaceAll("'", "'\\''")}'`;
  return `(trap '' HUP INT TERM; exec yes ${pipe} >${pipe} 2>/dev/null &)\n${command}`;
}

/** The groups of the commands made by `held`, which are those with a holder or a shell that is yet to start it. */
function heldGroups(table, hold) {
  // More than the pipe's name, which a user's `lsof` or `grep` may have too.
  const holds = new RegExp(`(^\\S*|exec )yes .*${basename(hold)}`);
  return new Set([...table.values()].filter(({command}) => holds.test(command)).map(({group}) => group));
}

/**
 * Returns a function that ends the holders whose groups are otherwise empty,
 * for after each command. An agent runs hundreds.
 */
export function createRelease(hold) {
  let alone = new Set();
  return async () => {
    const before = alone;
    const processes = [...(await processTable()).values()];
    alone = new Set(processes.filter(({pid, group, command}) => /^\S*yes /.test(command) && command.endsWith(basename(hold))
      && !processes.some(other => other.group === group && other.pid !== pid)).map(({pid}) => pid));
    // Linux lists processes one by one, and can miss one whose parent ended
    // meanwhile. So a holder goes when it was alone the last time too.
    for (const pid of alone) if (before.has(pid)) send('SIGKILL', pid);
  };
}

/**
 * Stops the pi process `child`, the leader of its own process group, and ends
 * every process it started: its group, the groups of the shell commands made by
 * `held` with `hold`, and all their descendants. Resolves when they are gone.
 * pi is asked first, and killed if it has not ended after five seconds.
 */
export async function stopAgent(child, hold) {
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
  const groups = new Set([child.pid]);
  send('SIGKILL', -child.pid);
  for (const deadline = Date.now() + GRACE_MS; Date.now() < deadline;) {
    const now = await processTable();
    const processes = [...now.values()];
    for (const group of heldGroups(now, hold)) groups.add(group);
    // An empty group's id may be given to another process.
    for (const group of groups) if (!processes.some(entry => entry.group === group)) groups.delete(group);
    const left = processes.filter(({pid, group, started}) => groups.has(group)
      || known.some(entry => entry.pid === pid && entry.started === started));
    if (!left.length) return;
    known.push(...descendants(now, left.map(({pid}) => pid)));
    for (const group of groups) send('SIGKILL', -group);
    for (const {pid} of left) send('SIGKILL', pid);
    await sleep(POLL_MS);
  }
}
