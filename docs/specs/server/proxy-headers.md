# Proxy headers

A proxy in front of the server can know who the users are, and say so in a header of each request. The server reads it when the [settings](access-settings.md#settings) name it. [Running the server](../../guides/running-the-server.md#sharing-it-over-tailscale-serve) shows how to set up Tailscale Serve and Cloudflare Tunnel.

## A user header

`--access-user-header` names the header with the user, such as `Tailscale-User-Login`. Its text is the user, and the [actor](item-fields.md#who-makes-a-change) of the changes. It has at most 256 bytes. If it is encoded as in [RFC 2047](https://www.rfc-editor.org/rfc/rfc2047), it is decoded, with `Q` and UTF-8 alone.

With `--access-level`, every request with a user has that level.

## Capabilities

`--access-capability-header` names a second header, such as `Tailscale-App-Capabilities`, with a JSON object. `--access-capability` says which of its entries is for rdm. That is a list of objects with a `level`:

| The header has | The level |
|---|---|
| `{"example.com/cap/rdm": [{"level": "write"}]}` | `write` |
| `{"example.com/cap/rdm": [{"level": "read"}, {"level": "sync"}]}` | `sync`, the highest |
| `{"example.com/cap/other": []}`, or the header is not there | None. The request is refused |
| An entry without one of the four levels, whatever stands beside it | None. The header cannot be read |

## Cloudflare Access

With `--access-cloudflare` the server reads the header `Cf-Access-Jwt-Assertion`, a JSON Web Token. The user is its `email`, and the level that of `--access-level`.

**The server does not check the token.** It looks neither at the signature nor at the time or the audience. `cloudflared` has to check them, with `access.required` in its configuration. Without that, whoever gets a request through the tunnel can claim any address.

A token without `email`, such as that of a service, names no user.

## Refusals

Each is a 403.

| Message | Cause |
|---|---|
| `The proxy in front of this server named no user …` | There is no user header, whatever the capabilities say |
| ``This request needs the `read` level …`` | There is a user, but no capability for rdm |
| `This request carries no Cloudflare Access token …` | The header is not there |
| `This request's Cloudflare Access token names no user …` | The token has no `email` |
| ``This server could not read this request's `<header>` header …`` | See below |

A header cannot be read when it

- is there twice, is blank, or has other characters than visible ASCII;
- is too long: over 1 KiB for the user, over 16 KiB for the capabilities or the token;
- has an encoding other than the one above, or a user that is too long or has a line break or a control character;
- has no JSON object with the capabilities, or an entry without a level;
- is no token of three parts with a JSON object as the second, or has an `email` that is no text.

The server prints a `WARN:` line then. It names the header and what is wrong with it, but not its value.
