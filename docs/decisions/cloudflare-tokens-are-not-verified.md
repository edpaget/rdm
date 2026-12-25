# rdm does not verify Cloudflare's tokens

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/rest-api.md` |

## Decision

Behind Cloudflare Access, rdm reads the user from the token that comes with a request. It does not check whether the token is genuine or still valid. `cloudflared`, which passes the requests on, has to be set up to do that. [Cloudflare Access](../specs/server/proxy-headers.md#cloudflare-access) says what that means, and [the guide](../guides/running-the-server.md#sharing-it-over-cloudflare-tunnel) how it is done.

## Why

- **The proxy is trusted already.** Behind any other proxy, rdm believes the header with the user's name, because only the proxy can reach the server. With `cloudflared` it is the same.
- **Half a check misleads.** Whoever can write the header can also write a date that has not passed. To look at that alone stops nobody, and suggests that rdm validates tokens.

It has a price: if `cloudflared` is not told to check, whoever gets a request through the tunnel can claim to be anybody. The guide says which setting that is.

## Rejected

**Checking only that the token has not expired,** for the reason above.

## What would reopen this

None was recorded.
