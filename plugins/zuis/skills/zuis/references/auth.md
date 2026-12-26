# Auth and clients, as far as a bot meets them

`zuisd` wants a credential for every call, except `GET /v1/health`, the web files, `/openapi.json`
and the routes that hand out credentials. Two kinds of caller:

- **A person in a browser** signs in with the password (or an OIDC provider) and gets a session.
- **A program** is a *client*: a name and a secret that it trades for a token at `/v1/auth/token`.
  A token lasts 15 minutes. The `zuis` command is such a program.

## What `zuis` does for you

At its first start `zuisd` makes the client `local` and writes its name and secret into the client
file (`node/state/client`, see [state.md](state.md)). Before each command `zuis` reads that file,
gets a token and sends it. **A bot does not read the client file itself: the `zuis` command does.**
A bot needs no secret, no token and no `curl`.

`zuis auth status` says whether auth is on, which ways exist and which client this is. It prints
the path of the client file, never its content.

## What you may meet

| You see | Meaning | Do |
| --- | --- | --- |
| exit 2, "cannot read the client file" | `zuis` is not on the machine of `zuisd`, or `ZUIS_HOME` is not set | tell the person |
| exit 1 `invalid_client` | the client is off, or its secret changed | tell the person; do not try other clients |
| exit 3 | `zuisd` or the token issuer is not reached | tell the person; it is not yours to start |
| exit 1 `too_many_attempts` | a wrong secret, or the cap of tries a minute that the person set (there is none by default): the message says how many seconds to wait | wait that long |

## What belongs to the person

`zuis client add | ls | disable | enable | rotate`, `zuis auth setup-code | password |
sign-out-all | log` and the OIDC settings. They are for the person who runs `zuisd`.

- **Never disable or rotate the client `local`.** Every `zuis` command of every bot signs in as it:
  with `local` off, no bot can use `zuis`, and only the person can mend it (by starting `zuisd` with
  auth off on a loopback address and enabling it again).
- A setup code and a password are never yours to ask for, print or send.
- A secret that a client was made with is shown once. Do not store it in a bot's home.

A bot can read the files of `zuisd` as the same user, so auth tells programs from non-programs; it
does not tell one bot from another. `ZUIS_BOT` is a label, not proof.
