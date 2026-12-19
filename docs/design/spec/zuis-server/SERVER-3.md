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

zuisd reads its own `CLAUDE_CONFIG_DIR` once (`CORE-6`).

To resume a named session it looks for `<config dir>/projects/<slug>/<id>.jsonl` and never opens
it. The slug is the resolved path of the home with every UTF-16 unit that is not an ASCII letter
or digit replaced by `-`, so an emoji gives two. Measured on Claude Code 2.1.353. Claude Code
cuts a slug over 200 characters and adds a hash that zuis does not copy, so for such a home a
named session is refused.

At start-up zuisd checks the flags, loads the profiles, locks the state directory and loads the database (`SERVER-2`), asks each
engine for its version and listens. An engine that does not answer does not stop it.

On SIGINT or SIGTERM it stops taking requests and gives running commands time to finish, so that
what they did is stored.
