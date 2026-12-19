---
title: Bot records, names, lifecycle and epoch
status: active
follows: [PRN-10]
---

A bot name and a profile name match `[a-z][a-z0-9-]{0,31}`.

A record holds the name, the profile name, the home, the agent binding, the lifecycle, the epoch
and the creation time.

The lifecycle is what the user asked for last: `created`, `started` or `stopped`. It is not the
live state, which is the status and its reason (`CORE-3`).

The epoch starts at 0 and goes up by one on every successful start. A start that times out stores
the record as `started` and leaves the epoch as it was.

A terminal binding holds the engine name, the label, the expected process and, after a start, the
session id and the config directory (`CORE-6`). The label is `zuis-<bot>-<8 hex digits>` and is made at create. No pane id is
ever stored.

A list is sorted by name and returns at most 50 bots. `next` is the name to pass as `after`.
The query matches part of a name.
