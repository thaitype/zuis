# Where state lives

`ZUIS_HOME` is the one folder of `zuisd`; by default `~/.zuis`.

| What | Where under `ZUIS_HOME` | Changed by |
| --- | --- | --- |
| Profiles and other settings | `node/config/config.toml` | the person, by hand; read at the start of `zuisd` |
| The database: bots, profiles, the send log, the audit log, sessions of browsers | `node/state/zuis.db` (with `-wal`, `-shm`) | `zuisd` only |
| The client file: the name and secret that `zuis` signs in with | `node/state/client` | `zuisd`, once, at its first start |
| The signing key of tokens | `node/state/token-key` | `zuisd` |
| The keys of an OIDC provider, if one is set | `node/state/oidc-jwks.json` | `zuisd` |
| The lock of the running `zuisd` | `node/state/zuisd.lock` | `zuisd` |
| The hook logs that tell which conversation a bot is in | `node/state/sessions/` | the agents' hooks |
| The home of each bot | `node/bots/NAME/` (or the path given to `create`) | the bot, and its agent |

## What a bot must not touch

- **Never read, print, copy or change** `client`, `token-key`, `oidc-jwks.json` or `zuis.db`. With
  the client file or the signing key anyone can act as `zuisd`; the database holds the password
  hash and the whole send log. A bot runs as the same user as `zuisd`, so the file mode does not
  keep it out: only your own care does. `zuis` reads the client file itself.
- Do not change `config.toml`, the hook logs, or the home of another bot.
- Do not put the secret of a client, a setup code or a password into a message, a file in a home
  or a log: the send log keeps every message.
- Do not move or delete `ZUIS_HOME`. A home that is the user's own home folder, or that holds the
  folders of `zuisd`, is refused by `zuisd` (`home_not_allowed`).

## Upgrading

`zuisd` 0.6 moves the files of 0.5 from `~/.config/zuis` and `~/.local/state/zuis` into
`ZUIS_HOME` at its first start. If a file is in both places it stops and names both paths. It is
the person's job.
