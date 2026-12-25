# Running the server

`rdm serve` gives one plan repo a web UI and a REST API. It serves the plan
repo your other `rdm` commands use. For a second plan repo, run a second server
on another port.

There are four ways to run it:

| | Who can reach it | What they may do |
|---|---|---|
| [On your own machine](#on-your-own-machine) | programs on that machine, your browser included | everything the server does |
| [Shared over Tailscale Serve](#sharing-it-over-tailscale-serve) | also the people your tailnet policy lets in | what the policy grants each of them: read, write, commit or sync |
| [Shared over Cloudflare Tunnel](#sharing-it-over-cloudflare-tunnel), not yet tried against a real tunnel | also the people your Cloudflare Access policy lets in | one level for all of them, which you choose |
| [With a service of your own that decides](#asking-a-service-of-your-own) | whoever can reach the address you give the server | what the service answers for each request |

This guide says how to set up each one. [The server](../specs/server/README.md) has the
reference.

## Who you trust

- **The server has no login.** On its own it answers only the machine it runs
  on. Every program there, under any user, may do everything the server does.
- **Shared over Tailscale, it also answers whoever the tailnet policy lets reach
  port 443** of that machine, and Tailscale tells it who each of them is.
- **Shared over Cloudflare, it has a public hostname.** Two things keep strangers
  out: a Cloudflare Access application in front of the whole hostname, and
  `cloudflared` checking the token of every request. Both must be on.
- **Shared in either way, programs on the machine can still claim to be anyone**,
  so you still trust all of them.
- **With a service of your own, it is as safe as that service.** It must check a
  secret in each request, such as a token, and not believe a plain name.
- **Web pages from elsewhere are not trusted.** When one is open in a browser on
  the machine and tries to change something, the server refuses. See
  [Cross-site requests](../specs/server/request-forgery.md#cross-site-requests).
- **The server is not meant for the public internet.** Do not put it behind
  Tailscale Funnel or a public proxy other than a Cloudflare Tunnel set up as
  below. Do not share it by giving `--bind` another address either: without a
  service of your own, the server then asks nobody who they are.
- **Whoever may read can read everything**: every project in the plan repo and,
  where a project's source repository is configured as a local path, the files
  committed there, which the [tour of a change](../specs/plan-data/tour-output.md#the-page) shows. See
  the [policy of `/ops`](../specs/server/operation-policy.md#the-policy).
- **Whoever can push to the plan repo's remote** is trusted like someone at the
  server's shell.

## On your own machine

```bash
rdm serve --port 8400 --changeset web-ui
```

Open `http://127.0.0.1:8400`. Nothing else needs to be set.

`--changeset web-ui` gives the server a set of uncommitted changes of its own.
It keeps what you edit in the browser apart from what you change in the terminal
you started the server from. After a restart with the same name, the server
finds its changes again.

Add `--allow-sync` to fetch, pull and push from the web pages. Every program on
the machine may then do so too.

## Edit, commit, sync

The buttons described here need JavaScript.

### Edit

A save is written to disk and staged, but not committed. Everyone who uses the
server shares one set of staged changes. A banner on the project pages counts
and lists them.

It leaves out files that you changed in an editor, or with `rdm` in a terminal.
Committing or discarding in the web UI does not touch those, unless the same
document is then saved in the web UI. The whole file then belongs to the
server's changes, with the work from the editor or terminal in it. **Discard
changes** deletes that work for good, and **Commit changes** commits it too. So
commit such work before anyone saves the same document in the web UI.

### Commit or discard

- **Commit changes** commits every file in the banner as a whole, whoever
  changed it. That includes what an editor or a terminal had changed in the file
  before it was saved in the web UI. Type a message, or leave it blank for a
  generated one. The commit's author is the git identity of the user who runs
  the server, not the person who pressed the button.
- **Discard changes** asks you to confirm, then sets every file in the banner
  back to the last commit, whoever changed it. That too includes the earlier
  work from an editor or a terminal. It cannot be undone.

If a file in the banner was changed outside the web UI after its last save there,
the commit is refused, and a discard leaves that file as it is.

You can also commit the server's changes at the shell. `rdm status` there counts
them among the files of "other changesets":

```bash
rdm commit --changeset web-ui -m "Update the plan"
```

To commit every save at once instead, start the server with `--autocommit`.
Nothing then waits to be committed or discarded, and with access levels every
edit needs `commit`.

More in
[Committing from the pages](../specs/server/staging.md#committing-from-the-pages).

### Fetch, pull and push

With `--allow-sync`, a line on the project pages says how many commits the plan
repo is ahead of and behind its default remote, as of the last fetch. If the plan
repo has no default remote yet, set one at the shell:

```bash
rdm remote add origin <url>
rdm config set remote.default origin
rdm commit -m "Set the default remote"
```

- **Fetch** asks the remote what is new, and brings the line up to date.
- **Pull** brings in the remote's commits: all of them, or none.
- **Push** sends your commits. Changes that are not committed stay behind, so
  commit first.

Pull keeps uncommitted work in files it does not change. Two things often
stop it:

- *You have uncommitted work in a file it would change.* Commit or discard that
  work, then pull again.
- *Both sides changed a document in ways that do not merge.* Commit everything,
  also what was changed outside the web UI. Then run `rdm remote pull` at the
  server's shell, edit each file it names, run `rdm resolve <file>` for it, and
  push. Until every file is resolved, the web UI does not commit or discard.

git runs as the user who runs the server, with that user's keys and credential
helpers. It cannot ask for a password, so run `rdm remote fetch` once as that
user to see that it works. Each operation is stopped after 45 seconds;
`--sync-timeout <SECONDS>` changes that.

More in [Syncing](../specs/server/syncing.md).

## Sharing it over Tailscale Serve

[Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve) passes
requests from your tailnet to the server and says who sent each one. You need:

- Tailscale 1.92 or later on the machine that runs the server.
- [HTTPS certificates](https://tailscale.com/docs/how-to/set-up-https-certificates)
  enabled for the tailnet. They put the machine's name in a public list of
  certificates.

The names below are examples. Replace `devbox.example.ts.net` with your
machine's name, and the email addresses with your own. Replace
`example.com/cap/rdm` with a name under a domain you control, and use the same
name in all three steps.

### Step 1: the tailnet policy

Add this to your
[tailnet policy file](https://tailscale.com/docs/reference/syntax/policy-file).
Do not replace what is already there:

```json
{
  "tagOwners": { "tag:rdm": ["autogroup:admin"] },
  "grants": [
    {
      "src": ["autogroup:member"],
      "dst": ["tag:rdm"],
      "ip":  ["tcp:443"],
      "app": { "example.com/cap/rdm": [ { "level": "read" } ] }
    },
    {
      "src": ["alice@example.com"],
      "dst": ["tag:rdm"],
      "ip":  ["tcp:443"],
      "app": { "example.com/cap/rdm": [ { "level": "sync" } ] }
    }
  ]
}
```

Everyone in the tailnet can read. Alice matches both grants and gets the higher
level, `sync`.

Each level includes the ones above it in this table:

| Level | Adds in the web UI | The grant's `app` line |
|---|---|---|
| `read` | seeing every page | `"app": { "example.com/cap/rdm": [ { "level": "read" } ] }` |
| `write` | saving edits | `"app": { "example.com/cap/rdm": [ { "level": "write" } ] }` |
| `commit` | **Commit changes** and **Discard changes** | `"app": { "example.com/cap/rdm": [ { "level": "commit" } ] }` |
| `sync` | **Fetch**, **Pull** and **Push**, if the server runs with `--allow-sync` | `"app": { "example.com/cap/rdm": [ { "level": "sync" } ] }` |

For example, this grant lets a group that your policy file defines edit:

```json
{
  "src": ["group:editors"],
  "dst": ["tag:rdm"],
  "ip":  ["tcp:443"],
  "app": { "example.com/cap/rdm": [ { "level": "write" } ] }
}
```

What `dst` should be depends on the machine:

- **A dedicated server**: apply `tag:rdm` to it.
- **Your own computer**: do not tag it. A tagged machine no longer counts as
  yours, so its own browser would be refused. Leave out `tagOwners` and use the
  machine's Tailscale IP address as `dst`, such as `"100.64.0.10"`.

### Step 2: rdm

On that machine:

```bash
rdm serve --port 8400 --changeset web-ui --allow-sync \
  --allowed-host devbox.example.ts.net \
  --access-user-header Tailscale-User-Login \
  --access-capability-header Tailscale-App-Capabilities \
  --access-capability example.com/cap/rdm
```

It must print a line that begins with `rdm serve: access from the proxy header`.
**If it prints `rdm serve: every request may` instead, stop.** The access
settings are missing, and everyone who reaches the server could write and
commit.

The server runs in the foreground. To keep it running, use the system's service
manager, as the user whose git credentials it should use. Give the access settings
as flags there, as above: a service that is started without `HOME` does not find
your configuration, and then lets everyone in. Look for the same line in the
service's log.

### Step 3: Tailscale

Only once the server has printed that line:

```bash
tailscale serve --bg --accept-app-caps=example.com/cap/rdm 8400
tailscale serve status
```

Open `https://devbox.example.ts.net`.

To stop sharing, repeat the command with `off` at the end:

```bash
tailscale serve --bg --accept-app-caps=example.com/cap/rdm 8400 off
```

`tailscale serve reset` stops it too, but clears every Serve setting of the
machine.

### The same level for everyone

To give every user the same level, start the server with `--access-level`
instead of the two capability flags:

```bash
rdm serve --port 8400 --changeset web-ui \
  --allowed-host devbox.example.ts.net \
  --access-user-header Tailscale-User-Login \
  --access-level read
```

Then leave `--accept-app-caps` out of the `tailscale serve` command, and the
`app` lines out of the policy. The level goes to every user who can reach the
machine, also people outside your tailnet you have shared it with.

### Who is refused

- **A user without the capability**, even if the policy lets them reach the port.
- **A request without a user**, whatever it was granted. Tailscale names no user
  for a tagged device or a request through Funnel. Opening
  `http://127.0.0.1:8400` on the machine itself is refused for the same reason.

The access settings work only while the server listens on its default address,
`127.0.0.1`, or another loopback address. With any other `--bind` it does not
start.

## Sharing it over Cloudflare Tunnel

> **This setup has not been tried against a real tunnel.** It follows what
> Cloudflare documents. Cloudflare does not say whether `cloudflared` still
> passes a request's token on after checking it, and rdm reads the user from that
> token. If the token does not reach rdm, every request is refused with "carries
> no Cloudflare Access token".

A [Cloudflare Tunnel](https://developers.cloudflare.com/tunnel/) gives the server
a public hostname. Cloudflare Access asks each visitor to log in, and adds a
signed token to every request that names the user by email address.

**rdm does not check the token's signature.** `cloudflared`, which runs on the
server's machine, must do that, and only does when you tell it to (`access` with
`required: true` in step 3). Without it, a request that gets past Access, or
around it, can claim any email address.

You need a domain on Cloudflare, a Zero Trust team, and `cloudflared` on the
machine that runs the server, with a tunnel created. The names below are
examples. Replace `rdm.example.com` with your hostname.

### Step 1: the Access application

Do this before the hostname leads anywhere. In Cloudflare Zero Trust, add a
[self-hosted application](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/self-hosted-public-app/)
for `rdm.example.com`:

- It must cover the **whole hostname**, with no path.
- Its policy names who may in, such as a list of email addresses. Add no policy
  that bypasses Access.

Note the application's audience (AUD) tag and your team name, the first part of
`<your-team-name>.cloudflareaccess.com`.

### Step 2: rdm

```bash
rdm serve --port 8400 --changeset web-ui \
  --allowed-host rdm.example.com \
  --access-cloudflare --access-level write
```

It must print a line that begins with
`rdm serve: access from the Cloudflare Access token`. **If it prints
`rdm serve: every request may` instead, stop.**

`--access-level` is what everyone the Access policy lets in may do: `read`,
`write`, `commit` or `sync`, as in [the table above](#step-1-the-tailnet-policy).
With `write`, people save edits, and you commit them at the shell with
`rdm commit --changeset web-ui`. There is no level per person: for that,
[ask a service of your own](#asking-a-service-of-your-own).

### Step 3: the tunnel

In the tunnel's configuration file:

```yaml
tunnel: <TUNNEL_UUID>
credentials-file: /etc/cloudflared/<TUNNEL_UUID>.json
ingress:
  - hostname: rdm.example.com
    service: http://127.0.0.1:8400
    originRequest:
      access:
        required: true
        teamName: <your-team-name>
        audTag:
          - <Access-application-audience-tag>
  - service: http_status:404
```

- `access` with `required: true` makes `cloudflared` check the token. For a
  tunnel that you manage in the dashboard, turn on **Protect with Access** for the
  hostname instead.
- Set no `path` for the hostname, and no `httpHostHeader`: with it the server sees
  another host than the browser asked for, and may take forms for forged.

Then add the hostname's DNS record and run the tunnel:

```bash
cloudflared tunnel route dns <TUNNEL_UUID> rdm.example.com
cloudflared tunnel run <TUNNEL_UUID>
```

### Step 4: check it

- In a private browser window, `https://rdm.example.com` must show the login of
  Cloudflare Access, not rdm.
- On the server's machine, rdm itself must refuse a request that did not come
  through the tunnel:

  ```bash
  curl http://127.0.0.1:8400/
  ```

  The answer is a `403` that says "carries no Cloudflare Access token".
- After you log in, rdm's pages must open. If each says "carries no Cloudflare
  Access token", the token does not reach rdm, and this setup does not work.

### Who is refused

- **A request without a token.**
- **A program that logs in with a Cloudflare service token**: its token names no
  user. To let one in, [ask a service of your own](#asking-a-service-of-your-own)
  instead.

As with Tailscale, the server does not start with any other `--bind` than a
loopback address.

## Asking a service of your own

Use this when something you run already decides who may do what, from an
`Authorization` header, a session cookie or the like, or when neither setup above
fits. It also suits one that is close: a hook that is sent
`Cf-Access-Jwt-Assertion` can check that token's signature itself, and give each
person a level.

You write a small HTTP service, a hook, that runs on the server's machine. For
each request rdm sends it the headers you name, and asks whether the request may
have a level for an operation:

```json
{"level": "write", "operation": "web.task-update"}
```

It answers whether to allow it, and who it is:

```json
{"allow": true, "user": "ed@example.com"}
```

Then start rdm with the hook's address and the headers it needs:

```bash
rdm serve --port 8400 --changeset web-ui \
  --access-hook http://127.0.0.1:9000/authorize \
  --access-hook-headers Authorization
```

It must print a line that begins with
`rdm serve: access from the authorization hook`. Behind a proxy, also set
`--allowed-host` to the name in the browser's address bar.

- **A browser does not send `Authorization` by itself**, and rdm never asks it to
  log in: it answers `403`. So the header alone serves programs, not the web UI.
  For the web UI, put a proxy in front that adds a header to each request, or
  name `Cookie` if another service on the same hostname sets a session cookie.
- **While the hook is down, too slow or answers something rdm does not
  understand, every request is refused.** rdm prints a `WARN:` line that says
  which.
- **The hook is asked about every request**, so it must be quick.
- With another `--bind` than loopback, the headers cross that network
  unencrypted.

[Authorization hook](../specs/server/authorization-hook.md) has all the questions and
answers.

## When it does not work

| You see | Look at |
|---|---|
| `403`, and the answer mentions `--allowed-host` | `--allowed-host` must be the name in the browser's address bar |
| `403`, "named no user" | the request did not come through Tailscale Serve, or came from a tagged device |
| `403`, "needs the `read` level" | `--accept-app-caps`, the grant, and the capability's name, which must be the same in all three steps |
| `403`, "carries no Cloudflare Access token" | the request did not come through the tunnel; or the hostname has no Access application; or `cloudflared` does not pass the token on |
| `403`, "token names no user" | the request was made with a Cloudflare service token |
| `403`, "could not read this request's … header" | the `WARN:` line the server printed, which says what is wrong |
| `403`, "authorization hook did not allow this request" | your hook said no; `Authorization` is missing if you use a browser without a proxy that adds it |
| `403`, "authorization hook gave no answer this server can use" | whether the hook runs, and the `WARN:` line the server printed |
| No commit or sync buttons | whether anything is uncommitted, for the commit buttons; the user's level, or what the hook answers for `commit` and `sync`; `--allow-sync` for the sync buttons; JavaScript |
| A sync fails for want of a password or key | run `rdm remote fetch` at a shell as the user who runs the server |

## A plan directory that is not a git repository

The server also serves a plan directory without git. Pages work, and saves are
written to disk. But there is nothing to commit, discard or sync:

- Pages show no banner, no sync line and no History link. "Last changed" shows a
  dash.
- A document's history address answers `404`. The API's commit, discard and sync
  operations answer `409`.

The messages the server prints at start and after each save still speak of staged
changes and `rdm commit`. Ignore them here.

To find out which kind you have, run `rdm status`. Without git it fails with
"failed to open git repository". `rdm init` creates a new plan repo with git.

## See also

- [Access settings](../specs/server/access-settings.md#settings): the same settings as
  environment variables or in your own configuration.
- [Proxy headers](../specs/server/proxy-headers.md): how the headers are read.
- [Configuration](../specs/plan-data/configuration.md#keys): the `[server]` keys of your own
  configuration.
