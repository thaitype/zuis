---
title: Commands, exit codes and hints
status: active
follows: [PRN-5, PRN-6]
---

`zuis` turns each command into requests to zuisd. The address is `--url` or `ZUIS_URL`, by
default `http://127.0.0.1:7420`.

| Command | Does |
| --- | --- |
| `create <name> --profile <p> [--home <dir>]` | creates a bot; a relative home is made absolute here |
| `start <name> [<message>] [--continue \| --session <id>]` | starts, continues or resumes; `-` reads the message from standard input |
| `stop <name>` | stops |
| `rm <name> [--force]` | removes the record; the home is kept |
| `ls [--search <text>]` | lists every page |
| `send <name> <text>` | sends; `-` reads the text from standard input, up to 5 MiB |
| `peek <name> [-n <lines>]` | shows the screen, 80 lines by default |
| `keys <name> <key>... [--epoch <n>]` | presses keys; without `--epoch` it reads the current one first |
| `profiles` | lists profiles |

| Exit | Meaning |
| --- | --- |
| 0 | done |
| 1 | zuisd refused |
| 2 | bad arguments, address or bot name |
| 3 | zuisd or the token issuer not reached (`CLI-3`), or zuisd's answer was lost on a command that types nothing |
| 4 | a message or keys may or may not have arrived |

A start with a message exits 0 if it was delivered, 4 if it may or may not have arrived, and 1
if the bot was started but the message was not sent.

Exit 4 covers a lost answer to `send` or `keys`, keys refused with `engine_failed` and
`retry_safe` false, and a send whose outcome is not `delivered`. After it, look at the screen
before sending again.

A lost answer to a start with a message exits 4. A lost answer to another `start`, to `stop` or
to any command that types no text of the user's exits 3. The
message says that the request may have been carried out.

For some refusals a hint names the next command.

| Code | Hint |
| --- | --- |
| `bot_not_started`, `no_session` | `zuis start <name>` |
| `bot_not_running`, `bot_missing` | `zuis start <name> --continue` |
| `bot_blocked`, `bot_not_ready`, `start_timeout` | `zuis peek <name>` |
| `bot_working` | wait, then try again |
