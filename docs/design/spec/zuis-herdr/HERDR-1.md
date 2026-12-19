---
title: Herdr calls and how their errors map
status: active
follows: [PRN-5, PRN-7]
---

zuis speaks to Herdr over its Unix socket: one JSON line per request and per answer, on a new
connection each time. Herdr promises no compatibility, so unknown fields are ignored.

| Engine method | Herdr calls |
| --- | --- |
| `check` | `ping` |
| `find` | `pane.list`, then `pane.get` and `pane.process_info` for each labelled pane |
| `start_session` | `workspace.create`, `pane.rename`, `pane.send_input` |
| `submit` | `pane.send_input` with the text and `Enter` in one call |
| `send_keys` | `pane.send_keys` |
| `peek` | `pane.read` with source `recent_unwrapped` |
| `stop_session` | `pane.close` |

The agent status `idle` and `done` are the hint idle. `done` is idle that nobody has looked at.

One answer is waited for 5 seconds and read up to 16 MiB. A connect that finds no socket, or one that nothing listens on, is
`NoServer`; any other failed connect is `Unavailable`. Once
the request is being written, a broken, cut off or unreadable answer is `Lost`. The error
`pane_not_found` is `NotFound`; any other error is `Rejected`, and so is a result without the
expected fields.

`C-c` and `C-d` are sent as `ctrl+c` and `ctrl+d`, and a space as `Space`. These names are measured on Herdr 0.9.5.
