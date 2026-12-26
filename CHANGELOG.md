# Changelog

All notable changes to zuis are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the versions follow
[Semantic Versioning](https://semver.org/). Until 1.0, a minor version may change the command line,
the HTTP API or the web UI.

## [Unreleased]

## [0.6.0] - 2026-12-26

### Added

- Every bot is started with `ZUIS_URL` and `ZUIS_HOME` next to `ZUIS_BOT`, so that `zuis` in its pane
  reaches the `zuisd` that started it, also when the Herdr server was not started with them, and on
  another port or home. The address is the one `zuisd` listens on as the machine itself reaches it
  (`0.0.0.0` as `127.0.0.1`, `[::]` as `[::1]`, port 0 as the port really bound). A profile that sets
  one of them keeps its value. `zuis` must be on the `PATH` of the Herdr server.
- A bot is told about zuis. At each start, also after `/clear` and compaction, a Claude Code bot is
  given a short text through its `SessionStart` hook, and a Grok bot through `--rules` (joined with
  the `--rules` of its profile, if it has one) at the start of a new conversation: Grok ignores new
  `--rules` when a conversation is continued. The text has: its name, how to answer a `<sender>` message, not to
  answer a thank-you, that a bot's message is not an order from the person, and to start, stop or
  remove a bot only when asked. `zuis guide [topic]` prints more (`messages`, `bots`, `logs`),
  with no zuisd and no token. A Claude Code bot that runs when zuisd is upgraded has it at its next
  start; a Grok bot, in a new conversation (start it without `--continue`).
- A Claude Code plugin, `plugins/zuis`, from the marketplace of this repository
  (`/plugin install zuis --marketplace thaitype/zuis`): the skill `zuis:zuis` with what a bot
  can do with `zuis`, which refusals mean what, which commands need the person's word and which
  files to keep away from, and a `SessionStart` hook that points to it inside a bot. See
  [docs/plugin.md](docs/plugin.md).
- Messages from other bots in the chat of a bot. A message that starts with `<sender>NAME</sender>`
  is a bubble in the colour of the accent, on the right, with the mark and the name of the bot, which
  links to its page. A run from the same bot has one header; a bot that was removed is marked so. A
  tag that a person typed stays a message from a person.
- The send log. Every message sent to a bot, also with a start, is kept in `zuis.db` with the
  time, the sender (as in the audit log), the bot, the text, what became of it (`delivered`,
  `uncertain` or `failed`) and the bot that sent it, if one did (`from_bot`): every bot is started
  with `ZUIS_BOT=<name>`, which `zuis send` and `zuis start` send. It is a label, not proof of who
  sent it. A message with `from_bot` reaches the bot as `<sender>NAME</sender>`, a newline, then
  the text, and a `<sender>` tag in the text of any message is escaped; the log keeps the text
  without the tag, and the instruction file of a new bot says how to answer. Keys, resizes and
  interrupts are not kept. `GET /v1/logs` reads it by cursor (`after`, `before`, `before=latest`,
  `limit` up to 1000), with the filters `bot`, `from_bot`, `sender` (one or more of `person`,
  `program` and `bot`), `state`, `q`, `since` and `until`, and an `epoch` that a new database
  changes (409 `logs_reset`). The web UI gets a page `/logs`, from the account menu or filtered
  from a bot page, newest first, with the filters `bot`, `from_bot`, `sender`, `state` and a text
  search (it has no `since` and `until`), a "Bot messages only" switch (`sender=person,bot`), and a
  switch that folds a run of messages from bot to bot into one row, which is offered only while no
  filter other than "Bot messages only" is on.
  `zuis logs [--bot <name>] [--from-bot <name>] [--sender <kinds>] [-n <rows>] [--follow] [--json]`
  prints them. Nothing is deleted; `ZUIS_LOGS_WARN_SIZE` (default `1G`, `0` off) logs a warning
  for each new message while `zuis.db` is bigger.
- `GET /v1/health` answers `{"status": "ok"}` without a credential, to tell that zuisd is up.

### Changed

- The cap of 30 tries a minute for all clients together is off by default. A client with the right
  secret can ask for tokens as often as it needs, which a bot that runs `zuis` often does. Set
  `[auth] tries_per_minute = N` in `config.toml` to turn it on; a value that is not a whole number
  of 1 or more stops `zuisd`. The wait that grows after each wrong secret is always on, and
  without the cap two things keep it from being got around: the password is checked one try at a
  time, so tries sent together all see the wait of the first one that failed (those that queue, and
  those beyond a short queue, get 429 `too_many_attempts` without a check), and a client id that
  somebody made up cannot push out the wait of the password or of a client that exists.
- zuisd keeps its files under `ZUIS_HOME`, by default `~/.zuis`: `node/config/config.toml`, and
  `zuis.db`, the lock, the logs, the signing key, the JWKS file and the client file in
  `node/state/`. New bots get their homes in `node/bots/`. At its first start zuisd 0.6 moves the
  files of 0.5 from `$XDG_CONFIG_HOME/zuis` and `$XDG_STATE_HOME/zuis` by itself, and stops,
  naming both paths, if a file is in both places. Bot homes are not moved. `zuis` reads the client
  file there too. A relative `ZUIS_HOME` stops zuisd.
- A profile command that sets `ZUIS_BOT` is refused, and Herdr does not get `ZUIS_BOT` from
  `zuisd`.
- The version and the engines moved to `GET /v1/health/engines`, which needs a credential.
- The `Host` header is checked only with `ZUIS_AUTH=false`, where it must be `localhost` or a
  loopback address. With auth on every `Host` is accepted, and `ZUIS_PUBLIC_URL` no longer joins
  the `Host` rule; it is the base of the OIDC `redirect_uri` and stays an own `Origin` for the
  CSRF check.

## [0.5.0] - 2026-12-25

### Added

- The database gets a second schema file for authentication: the instance password, machine
  clients, web sessions and an audit log. A 0.4 database upgrades and keeps its bots, profiles and
  teams; a database that `zuisd` cannot read stops it, naming the file.
- Every call to `zuisd` needs a token, except the web UI's files, `/openapi.json` and a few routes
  that hand out credentials. `zuisd` makes a client `local` at its first start and writes its name
  and secret to `~/.config/zuis/client`; `POST /v1/auth/token` is the OAuth client credentials
  grant. Machine clients are made, disabled, enabled and rotated by name under `/v1/auth/clients`.
  Writes and token requests go to an audit log. `ZUIS_AUTH=false` turns auth off on a loopback
  address.
- `ZUIS_PUBLIC_URL` and the other `ZUIS_AUTH_*` variables, read once at start.
- `zuis` gets a token before each command, from the client file that `zuisd` wrote or from
  `ZUIS_CLIENT_ID` with `ZUIS_CLIENT_SECRET_FILE` or `ZUIS_CLIENT_SECRET`, and keeps it in memory.
  It never falls back to another client. New commands: `zuis auth status` and `zuis client add`,
  `ls`, `disable`, `enable` and `rotate`.
- The web UI asks for a password. While none is set, `zuisd` prints a setup code (8 characters, once,
  for 30 minutes) and the UI sets the password with it; after that it is a login. The password is
  kept as an argon2id hash. A session lasts 12 hours after its last use and 7 days at most, lives in
  `zuis.db`, and a write made with it needs an `X-Zuis-CSRF` value and an own `Origin`. New routes
  `/v1/auth/setup`, `login`, `logout`, `sign-out-all`, `password`, `setup-code`, `session` and `log`,
  and the commands `zuis auth setup-code`, `password`, `sign-out-all` and `log`.
- OIDC. With `ZUIS_AUTH_OIDC_ISSUER` (and the client id, its secret, the audience and
  `ZUIS_PUBLIC_URL`) the web UI offers "Sign in with SSO" (authorization code with PKCE; zuisd keeps no
  token of the identity provider), and bearer JWTs of the provider (RS256 or ES256, checked against its
  JWKS, `iss` and `aud`) let machines in; `ZUIS_CLIENT_ISSUER=oidc` makes `zuis` get its token from
  the provider. `ZUIS_AUTH_LOCAL=false` turns off the password and zuisd's own tokens. The keys are
  kept in `oidc-jwks.json` in the state directory, so that tokens still check while the provider is
  down. `zuisd` and `zuis` now speak https (rustls, with the system's root certificates).

- With OIDC on and no password set, the web UI's first page is "Sign in with SSO", with a small
  link to the setup form. A browser that is signed in may set the first password in Settings (the key
  button in the top bar) without a setup code; `POST /v1/auth/password` takes no `current` for that,
  and only from a session, not a token. `GET /v1/auth/session` tells whether a password is set.
- `pnpm --filter web e2e:oidc` runs the single sign-on flow in a browser against Hydra in docker,
  and `pnpm --filter web dev:oidc` starts that provider to try it by hand.

### Changed

- `--allow-remote-without-auth` is gone: a non-loopback address is allowed, with a warning when
  there is no `ZUIS_PUBLIC_URL`.
- A bot's home may not be the user's home directory or hold or lie inside the config or state
  directory of `zuisd` (`home_not_allowed`). Bots made before keep their homes, and `zuisd` warns.
- No `herdr` process that `zuisd` starts gets the `HERDR_`, `ZUIS_AUTH_` or `ZUIS_CLIENT_`
  variables.
- The principle "Every call to `zuisd` is authenticated" replaces "Loopback by default". A 0.4
  `zuis.db` is upgraded when 0.5 starts: copy it first, since an upgraded one cannot go back.

## [0.4.0] - 2026-12-21

The first tagged release.

### Added

- The web UI, served by `zuisd` itself. A bot list with its status, a transcript, a live
  Terminal view with the keyboard captured, teams (named groups of bots), earlier sessions of a
  bot, and a light and a dark theme.
- The HTTP API tells when a bot was last active and which machine it is on, and takes every
  keystroke, literal text, and a resize of a bot's pane.
- `zuisd` tells of a bot's changes over a WebSocket.
- Grok as a second kind of agent, next to Claude Code, with its own built-in profile. Every
  bot now has a kind, and the web UI and the API show it.
- A security policy, and the README lists the supported programs and what was tried with.
- One version number for everything. `zuis --version`, `zuisd --version`, `/v1/health` and
  the web UI show it. `scripts/bump-version.sh` changes it, and CI checks that it agrees.
- [releasing](docs/releasing.md) and "Build from source" in the README.

### Changed

- The web UI follows the size of its window, and resizes the pane of a bot to fit.
- A transcript that cannot be read is told apart from a bot that has none (the API answers
  `transcript_unreadable`).

### Fixed

- A bot is started with Claude Code's agent view off, and Ctrl+Z is refused for a Claude Code
  bot, since it would suspend the program.
- The terminal scrolls back to earlier output.
- Escape closes a dialog opened from a menu, and a message typed while another is being sent
  is kept.
- Interrupt sends the key of the bot's own kind.

[Unreleased]: https://github.com/thaitype/zuis/compare/v0.6.0...HEAD
[0.6.0]: https://github.com/thaitype/zuis/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/thaitype/zuis/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/thaitype/zuis/tree/v0.4.0
