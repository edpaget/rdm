# Running pi in a container

A container limits what the commands of [pi](pi-support.md) and its agents can reach. That matters most for [a run that nobody watches](pi-roadmap.md#unattended-runs).

## What it protects

**It limits** what commands see to the directories you mount and the variables you pass. They do not see your home directory, your SSH keys, your other projects or the processes of your machine. When the container ends, every process in it ends.

**It does not limit** what a command does with what it can reach. It can still

- change or delete everything you mount: the repository with all its branches, and the plan repo. That includes `.git/config` and `.git/hooks`, from which git runs commands on your machine the next time you use the repository there,
- read the login token, which an agent needs, and send it somewhere,
- use the network: the internet, and what your machine lets the container reach.

**pi's trust setting is no protection here.** With Claude behind pi, the hooks in a branch's `.claude/settings.json` run as soon as an agent starts in its checkout, [whatever pi trusts](../specs/lane/pi-agents.md#trust). So for a branch of somebody you do not trust,

- mount clones that you made for this purpose, of the repository and of the plan repo, and read what changed before you use them outside the container,
- pass a token that you can revoke, and revoke it afterwards.

## Building the image

You need a release of rdm later than 0.25.0, which has neither the extension nor its skills. The Linux binary needs glibc 2.39 or later, so the image is based on Debian 13. The one in pi's own documentation, Debian 12, is too old for it.

Put the settings that `rdm agent-config pi --skills` prints into a file `settings.json`, and next to it this `Dockerfile`:

```dockerfile
FROM node:24-trixie-slim

RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates git procps ripgrep xz-utils \
  && rm -rf /var/lib/apt/lists/*

# Add here what your project's build, tests and git hooks need.

RUN npm install -g @edpaget/rdm @earendil-works/pi-coding-agent @agentclientprotocol/claude-agent-acp

# The user of the container gets your user id, and so owns what you mount.
ARG UID=1000
RUN usermod --uid "$UID" node
USER node

COPY --chown=node settings.json /home/node/.pi/agent/settings.json
RUN pi install npm:pi-acp-provider && rdm agent-config pi --skills --user

ENTRYPOINT ["pi"]
```

```bash
docker build -t pi-rdm --build-arg UID="$(id -u)" .
```

`--user` installs rdm's skills for every project in the container, so pi does not have to trust yours to have them. Leave `defaultProjectTrust` as it is: pi then leaves out a project's own `.pi/` wherever it cannot ask. Set it to `always` only if you trust every branch of the repository.

## Starting it

Get a token for your Claude login with `claude setup-token`, and put it into the variable `CLAUDE_CODE_OAUTH_TOKEN`. Do not mount `~/.claude`: it holds your own login, your settings and your sessions of all projects.

```bash
repo=$HOME/work/shop/shop     # your repository
plan=$HOME/work/shop-plans    # your plan repo

docker run --rm -it --init \
  -v "$(dirname "$repo"):$(dirname "$repo")" \
  -v "$plan:$plan" -e RDM_ROOT="$plan" \
  -v pi-rdm:/home/node/.pi/agent \
  -e CLAUDE_CODE_OAUTH_TOKEN \
  -e GIT_AUTHOR_NAME="$(git config user.name)" -e GIT_AUTHOR_EMAIL="$(git config user.email)" \
  -e GIT_COMMITTER_NAME="$(git config user.name)" -e GIT_COMMITTER_EMAIL="$(git config user.email)" \
  -w "$repo" pi-rdm
```

- **The directory that holds the repository is mounted, at the same path.** rdm puts worktrees beside the repository, in `<repo>__worktrees`, and git records their absolute paths. Everything else in that directory is within reach too, so give the repository a directory of its own.
- **The volume `pi-rdm` keeps the list of models and your sessions.** A run with `-p` does not ask for Claude's models, so start an interactive session first, as above. Docker fills the volume from the image only while it is empty. After you build the image again, remove it with `docker volume rm pi-rdm`. That deletes the sessions too.
- **If git reports "dubious ownership",** the user ids differ. Build the image with the id that owns the repositories, or add them to git's `safe.directory` in the container.

## A run without questions

Leave out `-it` and add the prompt at the end. With `-i` but no `-t`, pi would wait for the end of its input before it does anything:

```bash
docker run --rm --init … pi-rdm -p "/skill:rdm-do <roadmap> <phase> --auto"
docker run --rm --init … pi-rdm -p --model acp/claude/opus "/skill:rdm-autopilot <roadmap>" > autopilot.log 2>&1
```

`--approve` is not needed, because the image has the skills. [Unattended runs](pi-roadmap.md#unattended-runs) says what to do before such a run, and how to tell how it ended.

You can approve a plan from your own machine, because it is the same plan repo. The container has no login for your git remotes, so push from there too.

## What was tried

On an ARM Mac, with pi 1.11.0, pi-acp-provider 2.1.2, claude-agent-acp 0.119.2 and rdm built from source: starting pi and Claude, a worktree, and commits in both repositories. Claude had a made-up token and a stand-in for its API. A real login, a whole phase and a Linux host were not tried.
