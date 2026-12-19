---
title: Status values and how they are decided
status: active
follows: [PRN-1, PRN-9]
---

`created` and `stopped` come from the stored lifecycle, and the engine is not asked. For a
started bot the status is worked out on every request, in this order.

| Condition | Status |
| --- | --- |
| The engine cannot be asked | `unavailable` |
| No pane has the label | `missing` |
| More than one pane has the label | `ambiguous` |
| The expected process is not in the foreground | `not_running` |
| The engine's agent name is not the one of the kind | `unknown` |
| Hint idle | `ready` |
| Hint working | `working` |
| Hint blocked | `blocked` |
| Hint unknown | `unknown` |

`unknown` means the agent runs and its readiness cannot be told. A kind without an engine agent
name is always `unknown` while it runs.

The hint is the engine's own view. It can be stale, which is why the process and the agent name
are checked first.
