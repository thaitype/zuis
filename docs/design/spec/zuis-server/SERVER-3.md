---
title: Start-up, configuration, directories and shutdown
status: active
follows: [PRN-8]
---

| What | Where |
| --- | --- |
| Config | `$XDG_CONFIG_HOME/zuis/config.toml`, default `~/.config` |
| State, lock, Herdr log, hook logs | `$XDG_STATE_HOME/zuis`, default `~/.local/state` |
| Bot homes | `$XDG_DATA_HOME/zuis/bots`, default `~/.local/share` |

A relative path in one of these variables is ignored. `HOME` must be absolute.

`config.toml` has `[profiles.<name>]` tables with `kind`, `command`, and optionally
`description`, `model` and `permission_mode`. A table with the name of a built-in profile replaces
it. A missing file is fine. An unknown field or a bad profile stops zuisd. The file is read once.

| Flag | Default |
| --- | --- |
| `--listen` | `127.0.0.1:7420` |
| `--allow-remote-without-auth` | off |
| `--herdr-session` | `default` |
| `--herdr-socket` | none |
| `--no-start-herdr` | off |
| `--max-message` | 32 KiB, at most 512 KiB |

zuisd reads its own config directory variable of each kind once (`CORE-6`, `CORE-8`).

The hook log of a bot is `sessions/<pane label>.jsonl` in the state directory: the directory has
mode 0700 and the file 0600. It is emptied at each start and removed with the bot.

At start-up zuisd checks the flags, loads the profiles, locks the state directory and loads the database (`SERVER-2`), asks each
engine for its version and listens. An engine that does not answer does not stop it.

On SIGINT or SIGTERM it stops taking requests and gives running commands time to finish, so that
what they did is stored.
