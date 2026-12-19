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
| `peek` | `pane.read` with source `recent_unwrapped`, and `pane.layout` or `pane.get` for the size |
| `resize` | `pane.get`, then the command below |
| `stop_session` | `pane.close` |

The agent status `idle` and `done` are the hint idle. `done` is idle that nobody has looked at.

One answer is waited for 5 seconds and read up to 16 MiB. A connect that finds no socket, or one that nothing listens on, is
`NoServer`; any other failed connect is `Unavailable`. Once
the request is being written, a broken, cut off or unreadable answer is `Lost`. The error
`pane_not_found` is `NotFound`; any other error is `Rejected`, and so is a result without the
expected fields.

The socket API cannot set the size of a pane. `resize` runs
`herdr terminal session control <terminal_id> --cols <n> --rows <n>` with `HERDR_SOCKET_PATH` set
to the socket, writes `{"type":"terminal.release"}` and reads the line `terminal.closed`. The
command exits with 0 also when it refuses, so only the reason `detached` is success. It is not
part of `herdr api schema` (measured on 0.9.5).

`pane.layout` keeps the old size after it, so the adapter remembers what it set for the terminal
of the pane. It says that size while `pane.get` shows the same terminal and row count; other rows
mean that an attached window took the size back.

`C-c` and `C-d` are sent as `ctrl+c` and `ctrl+d`, and a space as `Space`. These names are measured on Herdr 0.9.5.
