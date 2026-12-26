# Security

## Report a problem

Report it privately, through GitHub: open the **Security** tab of this repository and choose
**Report a vulnerability**. Please do not put it in a public issue.

Say what you did, what happened, and which commit you ran. Leave tokens, passwords and other
secrets out.

## What zuisd protects, and what it does not

Every call to `zuisd` needs a credential: a password or a single sign-on session in the web UI, a
token for a program. The exceptions are the web UI's files, `/openapi.json`, `GET /v1/health`
(which says only that `zuisd` is up) and the few routes that hand out credentials or say how to
get one. Everyone who is in has the same rights: they drive every bot, read its screen and can
run any command as the user `zuisd` runs as.

- `zuisd` listens on loopback only unless told otherwise, and does no TLS of its own. From another
  machine, put it behind an HTTPS proxy.
- Bots are not sandboxed. An agent runs as the same user as `zuisd`, can read its client file,
  its keys and its database, and so can drive the API.
- `ZUIS_AUTH=false` turns auth off, and is accepted only on a loopback address.

The three points above are known limits, not problems to report. A way to make a call without a
credential is one: please report it. See [limitations](docs/limitations.md#security).
