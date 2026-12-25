---
title: Starting a Herdr server
status: active
follows: [PRN-10]
---

zuisd starts a server only before a bot is started, only if the socket cannot be reached, and
only for a session given by name (`--herdr-session`). A server that answers slowly or oddly is left alone. With
`--herdr-socket` or `--no-start-herdr` none is started.

The server is `herdr --session <name> server`, in its own OS session, with `/` as directory, no
input, and its output appended to a log file. It outlives zuisd. It gets the environment of zuisd
without `ZUIS_BOT` and the `HERDR_`, `ZUIS_AUTH_` and `ZUIS_CLIENT_` variables, and its panes inherit that. The
same holds for every other `herdr` process zuis runs, and for an environment the caller
gives, so no auth secret reaches a bot (`SERVER-5`). A server that was already running keeps
the environment it was started with. zuis waits up to 5 seconds for it to
answer.

The socket of the session `default` is `herdr/herdr.sock` under `$XDG_CONFIG_HOME`, by default
`~/.config`. The socket
of another session is `herdr/sessions/<name>/herdr.sock`.

zuis never stops a server, because that ends every agent inside.
