---
title: The TerminalEngine contract
status: active
follows: [PRN-1, PRN-2, PRN-7]
---

| Method | Must do |
| --- | --- |
| `check` | say whether the engine answers, and its version |
| `ensure_running` | start the engine if it may; called only before an agent is started |
| `find` | return every pane with the label |
| `start_session` | run the command in the labelled pane if only a shell is there, else in a new labelled pane; check for a shell before typing |
| `stop_session` | close the pane |
| `submit` | give the text as one input, then press Enter |
| `send_keys` | press keys, mapped to the engine's names |
| `peek` | return the last lines of the screen |

A found pane carries its session reference, the foreground process names, the detected agent
name if the engine has one, and a hint: idle, working, blocked or unknown. A session reference is
good for one request and is never stored.

A shell is `bash`, `sh`, `zsh`, `fish`, `dash` or `ksh`.

| Engine error | Meaning | Core code |
| --- | --- | --- |
| `NoServer` | nothing is listening, so there are no panes; nothing sent | `engine_unavailable`, except as below |
| `Unavailable` | not reached, nothing sent | `engine_unavailable` |
| `Timeout`, `Lost` | the request may have been carried out | `engine_unavailable`, except for send and keys (`CORE-4`, `CORE-5`) |
| `NotFound` | no such pane | `bot_missing` |
| `Rejected` | the engine refused | `engine_failed` |

With `NoServer` the reason of a bot is `missing`, and stop has nothing to close and succeeds.
