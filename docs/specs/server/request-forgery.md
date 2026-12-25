# Request forgery

A page from elsewhere, open in the browser of somebody who can reach the server, could send requests to it. The server refuses these. The check stands in front of every address and asks for no user. It has nothing to do with [access levels](access-levels.md).

## Cross-site requests

A request that is not `GET`, `HEAD` or `OPTIONS` is refused when it comes from another site and has no JSON body.

- **It comes from another site** when the browser says so in `Sec-Fetch-Site`, with anything but `same-origin` and `none`. Without that header it does when `Origin` names another host than `Host`. `Origin: null` is another host too.
- **It has a JSON body** when it has one `Content-Type`, and that is `application/json` or ends in `+json`. A browser does not send such a request to another site without asking the server first, and the server never agrees.
- **A program such as `curl`** sends neither header, and is let through.

```console
$ curl -s http://127.0.0.1:8400/projects/demo/reviews/form -d target=task/fix-login -H 'Sec-Fetch-Site: cross-site' | jq -r .detail
a cross-site POST is refused unless its body is JSON: its Sec-Fetch-Site is `cross-site`
```

## Hosts

While the server listens on a loopback address, which is the default, it answers only for these hosts, on any port:

- `localhost`, `127.0.0.1` and the other addresses of the machine to itself;
- each `--allowed-host <host>`. `RDM_SERVER_ALLOWED_HOSTS` can have a list with commas instead, and any flag replaces it. No configuration file can add one.

This stops a page whose name was made to lead to this machine. Every request has to name its host, also one to `/healthz`.

- **An allowed host** is a name without scheme, port or path. `*` is not possible, and a name below it is another host. It is for a [proxy](../../guides/running-the-server.md) that passes on the name that it is reached by.
- **It does not make its pages trusted:** a form of another allowed host is refused as from another site.
- **With another `--bind`,** the hosts are not checked, and `--allowed-host` has no effect. The server says so. Whoever can reach the address can then use the server, unless there are [access settings](access-settings.md).

## Refusals

Each is a 403 with [problem details](errors.md#the-form), also for a browser. It does not have the header [`x-rdm-changeset`](staging.md#headers).

| Message | Cause |
|---|---|
| ``this server is bound to loopback and does not answer for the host `<host>` …`` | The host is not one of [these](#hosts) |
| `this server is bound to loopback and answers only a request that names its host …` | There is no `Host`, or it cannot be read |
| `a cross-site <method> is refused unless its body is JSON …` | The request is [cross-site](#cross-site-requests) |

`invalid --allowed-host: …`, and the same for the variable, stops the start: the value is no plain host name.
