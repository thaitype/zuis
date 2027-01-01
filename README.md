<p align="center">
  <img src="docs/assets/zuis-icon.png" alt="zuis logo" width="128">
</p>

# ZUIS

ZUIS (pronounced "Zeus") is a starter for building your own agent control system. A Rust daemon,
`zuisd`, runs coding agents as long-lived bots in [Herdr](https://herdr.dev) panes, and the
`zuis` command drives them. It is not a framework: you fork it and own every line.

Status: early. There is a command line, an HTTP API and a web UI, and any of them can still change.

ZUIS is not affiliated with Anthropic, xAI or Herdr. Each of their tools has its own terms.

## Requirements

- Linux (tried with real agents) or macOS (CI builds it and passes the tests there; not tried with real agents)
- Rust, from [rustup](https://rustup.rs): `rust-toolchain.toml` pins 1.98.0 and rustup installs it
- A C compiler (SQLite is built from source)
- `git`
- Node 22.12 or newer and pnpm, only for the web UI
- Herdr 0.9.5 (the version it was tried with)
- At least one of the programs below, signed in

Windows is not supported.

## Supported programs

| Program | Built-in profile | Tried with | Before the first bot |
| --- | --- | --- | --- |
| Claude Code | `claude` | 2.1.353 | run `claude` once by hand |
| Grok | `grok` | 2.0.25 | run `grok login` |

Grok works in its minimal mode only; see the [limitations](docs/limitations.md#grok).

## Build from source

There are no prebuilt binaries yet. Build from a clone of this repository (check out a tag such as
`v0.7.0` for a release):

```sh
pnpm install && pnpm --filter web build   # the web UI; leave it out for none
cargo install --locked --path crates/zuis-server
cargo install --locked --path crates/zuis-cli
```

`cargo install` puts `zuisd` and `zuis` in `~/.cargo/bin`, which `rustup` puts on your `PATH`. To
build in the repository instead, run `cargo build --release`: the binaries are then
`target/release/zuisd` and `target/release/zuis`. Build the web UI first either way, because
`zuisd` takes `web/dist` in when it is compiled.

`zuis --version` and `zuisd --version` print the version; so do `/v1/health/engines` and the account menu
of the web UI (the web version and the `zuisd` version, at its end). Releases are described in [docs/releasing.md](docs/releasing.md).

## Start the daemon

```sh
zuisd
```

```
zuisd listening on http://127.0.0.1:7420
```

A line saying that Herdr is not reachable yet is fine. `zuisd` starts it when the first bot needs
it.

`zuis` looks for `zuisd` at `http://127.0.0.1:7420`. If `zuisd` listens on another address
(`zuisd --listen 127.0.0.1:7430`, say), tell `zuis` where: set `ZUIS_URL=http://127.0.0.1:7430` or
pass `--url` to each command. `ZUIS_HOME` is not that: it says only where `zuis` finds its client
file (and where `zuisd` keeps its files), not the address.

Every bot is started with `ZUIS_URL` and `ZUIS_HOME` of this `zuisd`, next to `ZUIS_BOT`, so the
`zuis` command in its pane finds it. `zuis` itself must be on the `PATH` of the Herdr server: put
it in a folder that is on the `PATH` of the shell that starts `zuisd`, as `zuisd` starts Herdr with
its own environment, or start Herdr yourself with that `PATH`.

> **Every call needs a token,** except `GET /v1/health`, which says only that `zuisd` is up, and a
> few routes that hand out credentials. At its first start `zuisd` makes a client `local` and writes its name
> and secret to `~/.zuis/node/state/client` (mode 0600). A program gets a token with
> `POST /v1/auth/token` (the OAuth client credentials grant) and sends it as
> `Authorization: Bearer`. `zuis` does this by itself with the client file, or with the client in
> `ZUIS_CLIENT_ID` and `ZUIS_CLIENT_SECRET_FILE`. The web UI asks for a password: the first time, with
> the setup code that `zuisd` prints to standard error when it starts, and `zuis auth setup-code`
> makes a new one.
> With an identity provider (`ZUIS_AUTH_OIDC_ISSUER` and the variables of `SERVER-9`) the web UI also
> offers single sign-on, and `zuis` can get its token from the provider (`ZUIS_CLIENT_ISSUER=oidc`).
> `ZUIS_AUTH_LOCAL=false` leaves the provider as the only way in.
> `ZUIS_AUTH=false` turns auth off, only on a loopback address, and `zuisd` warns at every start.
> `zuisd` serves no TLS: from another machine, put it behind an HTTPS proxy and set
> `ZUIS_PUBLIC_URL`. Upgrading from 0.5 keeps your bots, but stop them and copy `zuis.db` first:
> zuisd 0.6 moves its files into `~/.zuis` at its first start, and you cannot go back.

Before you rely on it, read the [limitations](docs/limitations.md).

## The web UI

`zuisd` serves it on its own address: open <http://127.0.0.1:7420>. It is built into `zuisd`
from `web/dist` when `zuisd` is compiled, so build the UI first, as above. `--web-dir web/dist`
serves a directory instead, read on every request. See [web/README.md](web/README.md).

## A first session

Run these in a second terminal. A bot is made from a profile:

```console
$ zuis profiles
NAME    KIND         SOURCE   MODEL  DESCRIPTION
claude  claude-code  builtin  -      Claude Code
grok    grok         builtin  -      Grok

$ zuis create a --profile claude
created a (profile claude)
home: ~/.zuis/node/bots/a
```

Start it with a first message. A new home is a folder Claude Code has not seen, so it asks
whether to trust it. `zuis` does not type a message into a question:

```console
$ zuis start a "What is 2 + 2? Answer with the number only."
a: blocked (epoch 1)
started, but the message was not sent: bot_blocked: a: waiting at the question whether to trust the folder
hint: zuis peek a

$ zuis peek a -n 20
...
 Trust this folder?
...
 ❯ No, exit
   Yes, I trust this folder
```

Answer it with keys, then send the message:

```console
$ zuis keys a Down Enter

$ zuis ls
NAME  STATUS  REASON  WAITS  PROFILE  KIND         HOME
a     idle    ready   -      claude   claude-code  ~/.zuis/node/bots/a

$ zuis send a "What is 2 + 2? Answer with the number only."
delivered (43 bytes)

$ zuis peek a -n 12
❯ What is 2 + 2? Answer with the number only.

● 4
...
```

`STATUS` says what the bot is doing and `REASON` says more: a message goes in only when the reason
is `ready`. `WAITS` names what a `blocked` bot waits at, such as `trust`, `permission` or `draft`
(text in its input box). Bots start in Claude Code's `manual` permission mode, so it asks before it acts.
Answer those questions with `peek` and `keys` too.

Every message sent to a bot is kept in the send log, with who sent it and what became of it.
`zuis logs` prints it (`--follow` keeps printing new messages), and the web UI shows it at `/logs`,
from the account menu.

Stop it, and later continue the same conversation:

```console
$ zuis stop a
a: stopped (epoch 1)

$ zuis start a --continue "Now add 1. Answer with the number only."
a: idle (ready, epoch 2)
delivered (39 bytes)

$ zuis stop a
a: stopped (epoch 2)
```

A plain `zuis start a` begins a new conversation. To go back to an older one, give its id with
`--session`. It has to be a conversation saved for this bot's home. `zuis --json ls` shows the
current one as `agent_session`, which follows `/clear`. No command lists older ids yet; the API
does, at `GET /v1/bots/{name}/sessions`, and `GET /v1/bots/{name}/transcript` returns what was
said. With your own id in place of this one:

```console
$ zuis start a --session ca8df854-2da3-4c1c-8b6e-f4fe266fb448
a: idle (ready, epoch 3)

$ zuis rm a
error: bot_running: a is running

$ zuis rm a --force
removed a; its home is kept
```

`zuis --help` lists the commands. `--json` prints what `zuisd` answers, which for a bot includes
`last_active_at` and `machine`.

Claude Code bots start with its agent view off (`CLAUDE_CODE_DISABLE_AGENT_VIEW=1`), so that the
Left key cannot move a conversation to a background process that zuis does not see.

## Configuration

`~/.zuis/node/config/config.toml` is optional. It adds profiles, for example one for a second Claude
account:

```toml
[profiles.work]
kind = "claude-code"
command = "CLAUDE_CONFIG_DIR=~/.claude-work claude"
model = "haiku"
description = "Claude Code, work account"
```

A profile takes `kind` and `command`, and optionally `description`, `model` and
`permission_mode`. One named `claude` or `grok` replaces the built-in one. `zuisd` reads the file
once, so restart it after a change. A Claude Code command cannot have `--settings`: `zuisd`
passes its own, to be told when the agent moves to another conversation.

A profile can also be stored in `zuisd` over HTTP, with the same fields and a `name`. It works at
once. The command is never sent back. A call needs a token. This gets one from the client file
without printing the secret or putting it on a command line (the token lasts 15 minutes):

```sh
TOKEN=$(awk -F= '{a[$1]=$2} END{printf "user = \"%s:%s\"\n", a["client_id"], a["client_secret"]}' \
    ~/.zuis/node/state/client |
  curl -s -K - -d grant_type=client_credentials http://127.0.0.1:7420/v1/auth/token |
  sed -n 's/.*"access_token":"\([^"]*\)".*/\1/p')
```

```console
$ curl -s -H "Authorization: Bearer $TOKEN" -H 'content-type: application/json' -d '{"name":"haiku","kind":"claude-code","command":"claude","model":"haiku"}' http://127.0.0.1:7420/v1/profiles
{"name":"haiku","kind":"claude-code","description":null,"model":"haiku","source":"stored"}

$ zuis profiles
NAME    KIND         SOURCE   MODEL  DESCRIPTION
claude  claude-code  builtin  -      Claude Code
grok    grok         builtin  -      Grok
haiku   claude-code  stored   haiku
work    claude-code  config   haiku  Claude Code, work account

$ curl -s -H "Authorization: Bearer $TOKEN" -X DELETE http://127.0.0.1:7420/v1/profiles/haiku
```

Only a stored profile can be removed, and only when no bot uses it. There is no edit: remove it
and add it again. If `config.toml` has the same name as a stored profile, `config.toml` wins.

| What | Where |
| --- | --- |
| Bot homes | `~/.zuis/node/bots/` |
| Bot records, stored profiles and the send log | `~/.zuis/node/state/zuis.db` (SQLite) |

`ZUIS_HOME` moves `~/.zuis`. zuisd 0.6 moves the files of 0.5 from `~/.config/zuis` and
`~/.local/state/zuis` there at its first start; bot homes stay where they are. `rm` never deletes a
home.

It can also cap the tries a minute that `zuisd` takes for tokens and passwords, in all. There is no
cap by default; the wait that grows after each wrong secret is always on:

```toml
[auth]
tries_per_minute = 30
```

## More

- [The Claude Code plugin](docs/plugin.md): a skill that teaches a bot what it can do with `zuis`;
  install it with `/plugin install zuis --marketplace thaitype/zuis`
- [The Docker runtime](docs/docker.md): run a bot in a container, with an image of your own;
- [Limitations](docs/limitations.md): what `zuis` does not do, and what has not been tried
- [Security](SECURITY.md): how to report a problem, and what `zuisd` protects
- [Design documents](docs/design/README.md): what zuis keeps true and how each part behaves
- [HTTP API](api/openapi.json) (OpenAPI), with TypeScript types in [`api/`](api/)

## License

[MIT](LICENSE). See also [third-party notices](THIRD-PARTY-NOTICES.md).
