---
title: Commands, exit codes and hints
status: active
follows: [PRN-5, PRN-6]
---

`zuis` turns each command into requests to zuisd. The address is `--url` or `ZUIS_URL`, by
default `http://127.0.0.1:7420`.

An address `unix:<path>` is the runner's socket of a bot in a container (`RUNNER-1`). There `zuis`
can only send: `send` goes with the text alone, with no credential and no `from_bot`, since the node
sets the sender. Any other command is refused before anything is sent, with `this zuis can only send
from a bot in a container` (exit 1), and the runner refuses any other request with 403.

| Command | Does |
| --- | --- |
| `create <name> --profile <p> [--runtime local\|docker] [--home <dir>]` | creates a bot; `--runtime` is `local` by default, and a `local` bot gets a warning on standard error that it is not sandboxed, which does not stop the create (`CORE-11`); a relative home is made absolute here |
| `start <name> [<message>] [--continue \| --session <id>]` | starts, continues or resumes; `-` reads the message from standard input |
| `stop <name>` | stops |
| `rm <name> [--force]` | removes the record; the home is kept; for a `docker` bot a second line names its volume, kept or already gone |
| `ls [--search <text>]` | lists every page |
| `send <name> <text>` | sends; `-` reads the text from standard input, up to 5 MiB |
| `logs [--bot <name>] [--from-bot <name>] [--sender <kinds>] [-n <rows>] [--follow] [--json]` | prints the newest entries of the send log, with the filters of `GET /v1/logs`, 50 by default (`SERVER-6`); `--follow` then polls every 500 ms until stopped |
| `peek <name> [-n <lines>]` | shows the screen, 80 lines by default |
| `keys <name> <key>... [--epoch <n>]` | presses keys; without `--epoch` it reads the current one first |
| `profiles` | lists profiles |
| `guide [<topic>]` | prints what a bot needs to know about zuis; it asks nobody and needs no token (`CLI-4`) |
| `auth status` | whether auth is on, which ways, and which client this is (`CLI-3`) |
| `auth setup-code` | prints a new setup code, which sets a password in the browser |
| `auth password [--current-file <f>] [--new-file <f>]` | changes the password; the two come from the files, or from standard input, one line each |
| `auth sign-out-all` | ends every browser session |
| `auth log [-n <rows>]` | prints the audit log, newest first |
| `client add <name>` | makes a machine client and prints its secret once |
| `client ls` | lists the clients, without secrets |
| `client disable <name>`, `client enable <name>` | turns a client off or on |
| `client rotate <name>` | gives a client a new secret, printed once; its old tokens stop working |

| Exit | Meaning |
| --- | --- |
| 0 | done |
| 1 | zuisd refused, or refused the credential of the client (`CLI-3`) |
| 2 | bad arguments, address, bot or client name, or `ZUIS_CLIENT_*` variables that do not make one client |
| 3 | zuisd or the token issuer not reached (`CLI-3`), or zuisd's answer was lost on a command that types nothing |
| 4 | a message or keys may or may not have arrived |

With `ZUIS_BOT` set and not empty, `send` and a start with a message send it as `from_bot`, as it
is; zuisd refuses a bad one (exit 1).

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
| `client_not_found` | `zuis client ls` |
| `client_in_use` | `zuis client add <name>`, or enable another client |
