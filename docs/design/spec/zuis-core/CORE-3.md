---
title: Status and reason
status: active
follows: [PRN-1, PRN-9]
---

A bot has two levels of state. The reason is the detail, and the rules of the core go by it. The
status sums it up in six words that mean the same for every kind of agent.

## Reason

`created` and `stopped` come from the stored lifecycle, and the engine is not asked, except that a
bot whose runtime says `gone` is `gone` (below). For a started bot the reason is worked out on
every request, in this order. The bot's runtime is asked first (`CORE-11`).

| Condition | Reason |
| --- | --- |
| The runtime says the place the bot ran in has exited or is not there | `missing` |
| The runtime cannot be used now | `unavailable` |
| The runtime says `gone`: the container or the volume of a `docker` bot was removed outside zuis | `gone` |
| The engine has no server | `missing` |
| The engine does not answer as it should, also a runner that is not connected (`RUNNER-1`) | `unavailable` |
| No pane has the label | `missing` |
| More than one pane has the label | `ambiguous` |
| The expected process is not in the foreground | `not_running` |
| The engine's agent name is not the one of the kind | `unknown` |
| Hint idle | `ready` |
| Hint working | `working` |
| Hint blocked | `blocked` |
| Hint unknown | `unknown` |

`gone` is also the reason of a `created` or `stopped` bot whose volume is not there, or whose
container is not there although it was started before, since its start would be refused
(`runtime_gone`, `CORE-6`). A bot shown as `gone` also says which of the two is missing.

Without a server there is no pane and no agent, so the bot is stopped and can be started again. A
server that is slow or answers oddly may still hold the agent, so nothing is concluded.

`unknown` means the agent runs and its readiness cannot be told. A kind without an engine agent
name is always `unknown` while it runs.

The hint is the engine's own view. It can be stale, which is why the process and the agent name
are checked first.

A kind may read the screen instead, and then the screen decides, before the agent name and the
hint. Grok does: Herdr 0.9.5 reports it idle while it works and at the trust and sign-in questions.
Its screens are `ready` (the composer is empty), `working`, `blocked` (trust, sign-in, permission
card) and otherwise `unknown`. An `unknown` screen with the hint blocked is `blocked`.

## Status

The statuses are listed in the order of what needs a person first.

| Status | Reasons |
| --- | --- |
| `blocked` | `blocked` |
| `working` | `working` |
| `idle` | `ready` |
| `unknown` | `unknown`, `ambiguous`, `unavailable` |
| `created` | `created` |
| `stopped` | `stopped`, `not_running`, `missing`, `gone` |

The mapping has no wildcard: a new reason needs a status to build.

A status does not allow or refuse anything. Two bots with the status `stopped` can differ: one
was stopped by the user, the other has lost its agent.
