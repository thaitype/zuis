---
title: Moving the files of 0.5
status: active
follows: [PRN-10]
---

0.5 kept its files in `$XDG_CONFIG_HOME/zuis` (`config.toml`, `client`) and `$XDG_STATE_HOME/zuis`
(the rest), by default under `~/.config` and `~/.local/state`. zuisd moves them into `node/`
itself at start, before it reads `config.toml` or takes its lock. The move code is removed at 1.0.

- It first takes the lock of the old state directory. A 0.5 zuisd that still runs holds it, and
  zuisd stops without moving anything.
- It moves each file that exists by a rename. Across file systems it copies, syncs, then removes
  the old file.
- A file that is both in the old place and in the new one stops zuisd, naming both paths. Nothing
  is overwritten.
- The old hook logs (`sessions/*.jsonl` in the old state directory) are removed, not moved, since
  they are emptied at each start; so the old folder can be emptied.
- It prints one line for each file moved, and removes an old `zuis` folder that is left empty.
  Anything else left in one keeps the folder, and zuisd names it.
- Bot homes are never moved, also those under `$XDG_DATA_HOME/zuis/bots`.

The move reads `XDG_CONFIG_HOME` and `XDG_STATE_HOME` by the rules of 0.5 (a relative one is
ignored). Nothing else reads `XDG_STATE_HOME` or `XDG_DATA_HOME`. `XDG_CONFIG_HOME` still places
the socket of Herdr (`HERDR-3`).
