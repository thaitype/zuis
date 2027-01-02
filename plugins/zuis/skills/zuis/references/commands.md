# Commands

Every `zuis` command with its arguments and options. `--json` and `--url` are left out of each
entry: `--json` prints what `zuisd` answers, and `--url` (or `ZUIS_URL`) is the address of `zuisd`.
When this file and `zuis <command> --help` disagree, `--help` is right for the binary you have.

In a Docker bot only `zuis send` and `zuis interrupt` work (its `ZUIS_URL` is
`unix:/run/zuis/runner.sock`); any other command exits 1 with "this zuis can only send and
interrupt from a bot in a container".

Exit codes: 0 done; 1 `zuisd` refused; 2 bad arguments, names or `ZUIS_CLIENT_*`; 3 `zuisd` not
reached; 4 a message or keys may or may not have arrived. A refusal prints
`error: CODE: message`, and often `hint: …` with the next command.

## Look

| Command | Does |
| --- | --- |
| `zuis ls [--search TEXT]` | lists the bots: name, status, reason, profile, kind, runtime, sandbox, user (`1000 (you)` for the OS user of `zuisd`, another uid as a number, `-` when none), home |
| `zuis peek NAME [-n LINES]` | prints the screen of a bot, 80 lines unless `-n` says otherwise |
| `zuis logs [--bot NAME] [--from-bot NAME] [--sender KINDS] [-n ROWS] [--follow]` | prints the send log, the newest last: 50 rows unless `-n` (1 to 1000) says otherwise; `--sender` takes `person`, `program` and `bot`, joined by commas; `--follow` keeps printing new rows until stopped; messages that still wait come after the rows, as `queued` with `-` as ID |
| `zuis queue NAME` | lists the messages that wait for a bot, the next one first, and what the bot waits for |
| `zuis profiles` | lists the profiles a bot can be made from |
| `zuis guide [TOPIC]` | prints a short text built into `zuis` (`messages`, `bots`, `logs`); it asks nobody and needs no token |

## Talk

| Command | Does |
| --- | --- |
| `zuis send NAME TEXT` | types TEXT into the bot and submits it; `-` as TEXT reads standard input, up to 5 MiB; the text itself is limited to 32 KiB; to a busy bot it says `queued` and the message waits |
| `zuis send NAME TEXT [--queue \| --steer \| --now]` | only one of them; `--queue` waits until the bot is ready; `--steer` types into the turn under way where the bot can take that, else waits; `--now` stops the turn and types, else waits first in line; with none, as the bot was started |
| `zuis queue rm NAME ID` or `zuis queue rm NAME --all` | deletes a waiting message, or every one; the one being typed stays |
| `zuis queue move NAME ID [--before OTHER]` | puts a waiting message before another, or at the end |
| `zuis keys NAME KEY… [--epoch N]` | presses keys in order; without `--epoch` it reads the current one first |

The names of keys: `Enter`, `Escape`, `Tab`, `BackTab`, `Up`, `Down`, `Left`, `Right`, `Backspace`,
`Delete`, `Home`, `End`, `PageUp`, `PageDown`, `Insert`, `F1` to `F12`, `C-a` to `C-z`, `M-x` (Alt,
also with `Enter`, `Backspace` and the arrows) and any single printable character. `Ctrl+Z` is
refused for a Claude Code bot: it would suspend it. `--epoch` makes the keys fail with
`stale_epoch` if the bot was started again since, so that keys meant for one start do not reach
the next.

## Bots

| Command | Does |
| --- | --- |
| `zuis create NAME --profile P [--runtime local\|docker] [--home DIR]` | makes a bot; `--runtime` is where it runs: `local` (the default; prints a warning that it is not sandboxed) or `docker` (a container, with a volume as its home); DIR goes only with `local`, must be absolute and empty or missing; the default is a folder of `zuisd` |
| `zuis start NAME [MESSAGE] [--continue \| --session ID]` | starts the agent; MESSAGE is sent when it is ready, `-` reads it from standard input; `--continue` resumes the conversation of the last start; `--session` resumes a conversation of the home (a UUID) |
| `zuis stop NAME` | ends the agent; stopping a stopped bot is exit 0 |
| `zuis interrupt NAME` | ends the turn under way with the key of the agent; at a ready bot it does nothing; no key is pressed at a question, or with Grok while there is text in its input box (`bot_blocked`), or when the state cannot be told (`bot_not_ready`) |
| `zuis rm NAME [--force]` | forgets the bot and keeps its home; for a `docker` bot the container goes, the volume stays, and a second line names it; `--force` stops it first, else a running bot is `bot_running` |

A start with a message: exit 0 if the message was delivered, 4 if it may or may not have arrived,
1 if the bot started but the message was not sent.

## Auth and clients

| Command | Does |
| --- | --- |
| `zuis auth status` | whether auth is on, which ways, and which client this is |
| `zuis auth setup-code` | asks for a new setup code, which sets the password in a browser |
| `zuis auth password [--current-file F] [--new-file F]` | changes the password (the two come from the files, or from standard input, one line each) |
| `zuis auth sign-out-all` | ends every browser session |
| `zuis auth log [-n ROWS]` | prints the audit log, newest first |
| `zuis client add NAME` | makes a machine client and prints its secret once |
| `zuis client ls` | lists the clients, without secrets |
| `zuis client disable NAME`, `zuis client enable NAME` | turns a client off or on |
| `zuis client rotate NAME` | gives a client a new secret, printed once; its old tokens stop |

These are for the person who runs `zuisd`. See [auth.md](auth.md).

## Hints

| Code | Hint |
| --- | --- |
| `bot_not_started`, `no_session` | `zuis start NAME` |
| `bot_not_running`, `bot_missing` | `zuis start NAME --continue` |
| `bot_blocked`, `bot_not_ready`, `start_timeout` | `zuis peek NAME` |
| `queue_item_gone` | `zuis queue NAME`: the message is being typed, or has left the queue |
| `runtime_unavailable` (503) | the runtime of the bot cannot be used now (Docker is not set up or not running); the message says why: tell the person |
| `profile_not_for_runtime` (422) | the profile of a Docker bot sets a variable such as `CLAUDE_CONFIG_DIR` to a path on the machine of `zuisd`; the message names both; the person changes the profile (a path relative to the bot's home is right) |
| `runtime_gone` (409) | the container or the volume of a Docker bot was removed outside zuis; `zuis rm NAME` clears it; tell the person |
| `client_not_found` | `zuis client ls` |
