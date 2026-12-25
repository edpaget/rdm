# Access settings

These settings of `rdm serve` say who its users are and what [level](access-levels.md#the-levels) they have. [Running the server](../../guides/running-the-server.md) shows whole setups.

## Settings

| Flag | Gives |
|---|---|
| `--access-user-header <name>` | The header in which a [proxy](proxy-headers.md#a-user-header) names the user |
| `--access-capability-header <name>`, `--access-capability <name>` | The header with what the user was granted, and [which entry](proxy-headers.md#capabilities) in it has the level |
| `--access-cloudflare` | That the user is named by [Cloudflare Access](proxy-headers.md#cloudflare-access) |
| `--access-level <level>` | One level for every user |
| `--access-hook <url>` | The address of an [authorization hook](authorization-hook.md) |
| `--access-hook-headers <names>` | The headers that the hook is sent, with commas between them |
| `--access-hook-timeout <seconds>` | How long it has to answer |

Each has a variable and a key in the user's own configuration: see [configuration](../plan-data/configuration.md#keys) for these, their defaults, and [which one wins](../plan-data/configuration.md#which-value-wins). The plan repo's `rdm.toml` cannot set them, because a pull could then let somebody in. The server warns when it finds one there.

For a service, the flags are safest. A service that is started without `HOME` does not find the user's configuration, and would run without any access settings.

**The line that the server prints at the start** says what it goes by. It begins with `rdm serve: access from`, or with `rdm serve: every request may` when there are no settings.

## Which go together

One source names the user. These combinations start, and no other does:

| The user comes from | Settings | The level is |
|---|---|---|
| A header of a proxy | The user header, the capability and its header | What the capability says |
| A header of a proxy | The user header and a level | That level |
| Cloudflare Access | `--access-cloudflare` and a level | That level |
| A hook | The hook and its headers, and its timeout if you like | What the hook allows |

It makes no difference where each of them is set. `cloudflare` that is off counts as not set.

## Who can still get in

Settings for a proxy are only as good as the way to the server:

- **Only the proxy may reach the server.** With a proxy's headers, the server starts only when it listens on this machine itself, at `127.0.0.1` or another loopback address.
- **Every program on the machine can write the headers too,** under any user, and so claim any level.
- **The proxy has to remove these headers from what a client sends.** Tailscale Serve does that. Behind Cloudflare Access, `cloudflared` has to check the token.

A server with a hook starts at any address, since the hook is what decides. There the headers have to prove by themselves who is calling, as a token does and a name does not, and they cross the network without encryption.

rdm limits what known users do. It is not made to be open to the internet.

A [trusted extension](../extensions/trust.md#what-a-trusted-program-can-do) runs as the user of the server, whoever sent the request. What it asks of rdm is held to the level of the request, and what it does by itself is not.

## Refusals

The server does not start, and exits with 1. A mistake in these settings so never leaves it open.

| Message | Cause |
|---|---|
| `… says what a user may do, but nothing says who is calling …`, `… needs the header the proxy names the user in …` | A level or a capability without a user |
| `… names the user but not what a user may do …`, `… says who a user is but not what a user may do …` | A user without a level |
| `… gives every user one level and … takes it from a capability: set one of them` | A level and a capability |
| `… each say who is calling, and may disagree: set one of them` | Two sources of the user |
| `… does not go with …` | A level or a capability beside a hook |
| `… needs --access-capability-header too`, or the other way round | Only one of the two settings for a capability |
| `… needs the names of the headers that say who is calling …`, `… is about an authorization hook, and there is none …` | A hook without headers, or the other way round |
| `the proxy's headers are only believed on a loopback bind …` | `--bind` with another address |
| `invalid …` | A name, level, address or number is not valid |
| `… is set, but blank or not UTF-8 …` | A variable has no value |

A header that means something to HTTP, browsers or rdm cannot be the header of a proxy, for example `Host`, `Cookie`, `Authorization`, or one that begins with `Sec-` or `X-Rdm-`. The hook can be sent `Cookie` and `Authorization`, but none of the others.
