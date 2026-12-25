---
title: Getting a token
status: active
follows: [PRN-11]
---

`zuis` is a machine client of zuisd (`SERVER-5`). Before a command it gets a token, and it sends
the token as `Authorization: Bearer` on every request of that command.

## Which client

| Variable | Meaning | Default |
| --- | --- | --- |
| `ZUIS_CLIENT_ID` | the client's name | from the client file |
| `ZUIS_CLIENT_SECRET_FILE` | a file holding the secret | — |
| `ZUIS_CLIENT_SECRET` | the secret itself; `zuis` warns when it is used | — |
| `ZUIS_CLIENT_ISSUER` | where the client gets its token: `zuisd` or `oidc` | `zuisd` |

With `ZUIS_CLIENT_ID` set, `zuis` uses that client, and its secret from `ZUIS_CLIENT_SECRET_FILE`
or `ZUIS_CLIENT_SECRET`. Both set, or neither, is exit 2. Without `ZUIS_CLIENT_ID`, it reads the
client file that zuisd wrote, `$ZUIS_HOME/node/state/client`, by default under `~/.zuis`
(`SERVER-3`), which is always the client `local` of zuisd's own issuer. A relative `ZUIS_HOME` is
exit 2. Auth on and no client file is exit 2, with a message that says where zuis looked; when the
file of 0.5 is there instead, the message says to start zuisd 0.6 once, which moves it. `ZUIS_CLIENT_ISSUER` is read only with `ZUIS_CLIENT_ID`. Any other value is exit 2.

These variables are checked before zuisd is asked anything. With auth off the secret is not
read, and no token is asked for.

## Getting it

`zuis` reads `GET /v1/auth/status`, which says whether auth is on and gives the token URL of
zuisd and, with OIDC on, the IdP's token URL and zuis's audience.

- Auth off: `zuis` sends no token.
- `zuisd`: `POST /v1/auth/token` at zuisd.
- `oidc`: the IdP's token URL, with `audience` set to zuis's audience.

The token is kept in memory for one run and never written to disk.

## No fallback

A client that cannot get a token is an error, also when its issuer does not answer. `zuis` never
tries the client `local`, or the other issuer, by itself. For a client set by `ZUIS_CLIENT_*`
the message names the client and the issuer, and says how to use the client file instead: unset
`ZUIS_CLIENT_ID`, `ZUIS_CLIENT_SECRET` and `ZUIS_CLIENT_SECRET_FILE`.

A refused credential, at the token URL or later with 401, exits 1 and names the client and
where its secret came from. The IdP's own refusal (its OAuth `error`, such as `invalid_client`) is
the same. An issuer that does not answer exits 3, and so does `oidc` when zuisd does not know the
IdP's token URL (`oidc` is `null` in the status). The IdP's token URL may be `https`; the client
sends its name and secret in HTTP Basic auth, form-encoded, with `grant_type=client_credentials` and
`audience`.

## Commands

| Command | Does |
| --- | --- |
| `auth status` | whether auth is on, which ways, and which client this is |
| `auth setup-code` | gets a new setup code from zuisd and prints it |
| `auth password` | changes the instance password (a token cannot set the first one: use `auth setup-code`, or the browser's Settings). The current and the new one are read from `--current-file` and `--new-file`, or else one line each from standard input, with the echo off on a terminal, where the new one is asked twice. Standard input that ends too soon is exit 2 |
| `auth sign-out-all` | ends every browser session |
| `auth log [-n <rows>]` | prints the audit log, newest first |
| `client add <name>` | makes a client and prints its name and secret once |
| `client ls` | lists clients, without secrets |
| `client disable <name>`, `client enable <name>` | turns a client off or on |
| `client rotate <name>` | gives a client a new secret, printed once; its old tokens stop working |
