---
title: Start-up, configuration, directories and shutdown
status: active
follows: [PRN-8]
---

| What | Where |
| --- | --- |
| Config | `$XDG_CONFIG_HOME/zuis/config.toml`, default `~/.config` |
| State, lock, Herdr log | `$XDG_STATE_HOME/zuis`, default `~/.local/state` |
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

At start-up zuisd checks the flags, loads the profiles, locks and loads the state, asks each
engine for its version and listens. An engine that does not answer does not stop it.

On SIGINT or SIGTERM it stops taking requests and gives running commands time to finish, so that
what they did is stored.
