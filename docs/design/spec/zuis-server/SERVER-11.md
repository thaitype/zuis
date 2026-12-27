---
title: Settings, the queue's table and routes
status: draft
follows: [PRN-5, PRN-9, PRN-11, PRN-15]
---

The routes, tables and settings of 0.8: the queue (`CORE-14`), readiness (`CORE-15`), settings and
profile edit. The names of routes, fields, codes and tables are Proposed.

## Routes

| Route | Command | Success |
| --- | --- | --- |
| `POST /v1/bots/{name}/messages` | send; `mode` is `queue`, `steer` or `now`, the bot's default when left out | 200 |
| `GET /v1/bots/{name}/queue` | the `waiting` and `sending` messages, in order, and what the bot waits for | 200 |
| `DELETE /v1/bots/{name}/queue/{id}` | delete a waiting message; it becomes `cancelled`, `deleted` | 204 |
| `DELETE /v1/bots/{name}/queue` | delete every waiting message; one that is `sending` is left | 204 |
| `POST /v1/bots/{name}/queue/{id}/move` | move a waiting message, `{"before": <id>}`, or `{"before": null}` for the end | 200 |
| `POST /v1/bots/{name}/interrupt` | end the turn (`CORE-5`); the queue goes on (`CORE-14`); `from_bot` is optional, as on a send | 204 |
| `POST /v1/bots/{name}/ready` | Make ready; `{"clear_text": true}` lets it clear a draft (`CORE-15`) | 200 |
| `GET /v1/settings` | the settings | 200 |
| `PUT /v1/settings` | replace them | 200 |
| `PUT /v1/profiles/{name}` | edit a stored profile; without `command` it keeps its command | 200 |
| `POST /v1/profiles` | as in 0.7, and it may name `copy_command_from`, a profile whose command it takes | 201 |

- A move names another message, not a place, and needs no revision. Two browsers can move messages
  at the same time: each move is done in turn, and the last move of a message wins. A message that
  is no longer waiting, as `{id}` or as `before`, is `queue_item_gone`.
- The answer of a send is in `CORE-14`. `GET /v1/bots/{name}` and the list also give
  `waiting_for` and the number of waiting messages.
- The answers of a stop and of a start give the number of waiting messages they cancelled
  (`CORE-14`).
- The events socket (`SERVER-1`) also sends `{"channel": "queue"}` when the queue of the bot
  changed.
- A queue's messages are given whole, without paging: a list of thousands is not expected, and
  the queue has no limit.

| Code | Status | `retry_safe` | When |
| --- | --- | --- | --- |
| `queue_item_gone` | 409 | true | the message is being typed, or has left the queue |
| `draft_present` | 409 | false | Make ready would clear text, and `clear_text` is not set; the text is in `detail` |

## The sandboxed bot

A bot in a container may use every mode, as a local bot may (`CORE-14`). The runner's socket takes
two requests: a send, with `mode` as on the API and the receiver's default when it is left out,
and an interrupt of a bot. Everything else stays refused with 403: keys, start, stop, remove, Make
ready, queues, settings. The node sets the sender of both from the connection (`RUNNER-1`), and a
`from_bot` in a body is not taken.

For the security catalog, in `send-socket`, each with a test:

- `send-socket.send-only` goes, since it is no longer true. In its place
  `send-socket.only-these-requests`: "The socket answers a send and an interrupt, and nothing else:
  any other request is 403 refused."
- `send-socket.sender-from-connection` and the others stay, and cover the interrupt.
- A new limit, also in `docs/limitations.md`: "A bot in a container can stop, or join, the turn of
  any bot, a local one too." Who may do what is a later topic.

The audit row of an interrupt names the bot that asked: for a bot in a container from the
connection, for a local bot the label `ZUIS_BOT`, as on a send.

## The database

0.8 adds one schema file, the next number after 0.7's. The shipped files never change (`SERVER-2`).

- `send_queue`: one row per waiting or sending message: an id that is never reused, the bot, its
  place, the text after cleaning, `via`, `actor`, `from_bot`, the mode, `state` (`waiting` or
  `sending`) and the time it was queued.
- `settings`: one row per setting, by name.
- `profiles` gets the column `while_working`, `queue` for every row of 0.7.
- `logs` gets the columns `mode`, `queue_id` and `queued_at`, null for every row of 0.7 and for a
  message typed at once. No row of `logs` is changed (`SERVER-6`).

A row leaves `send_queue` in the same transaction that writes its row in `logs`. A 0.7 zuisd stops
at a database of 0.8, as at any database made by a newer zuisd (`SERVER-2`); going back needs the
copy of the database from before.

## The send log with the queue

- A message goes to `logs` once, when its fate is known: `delivered`, `uncertain`, `failed`, or the
  new `cancelled`, with its reason in `error`: `deleted`, `bot_stopped` or `bot_removed`, in the log
  and in the JSON. `queued` is no longer a state of a row: a message in the queue is in
  `send_queue`, which can change, and `logs` stays append-only.
- A send that is refused, such as to a bot that does not run, is a `failed` row as in 0.7.
- The answer of `GET /v1/logs` gets `queued`: the waiting messages that match the filters, oldest
  first, at most `limit`. Each has `queue_id`, the bot, the sender, the text, the mode, the time it
  was queued, its place and what it waits for. `state=queued` gives these
  alone. A reader that keeps passing `after` misses no row, as before.
- `zuis logs` prints the rows, then the waiting messages, marked `queued`, with `-` as `ID`. With
  `--follow` it prints a waiting message once, when it first sees it, and the row of its fate when
  that is written, with the same `queue_id`. With `--json` a waiting message is one line with
  `"state": "queued"` and `"id": null`.

## Settings

zuisd keeps its settings in its database. `config.toml` stays read-only.

| Setting | Means | Default |
| --- | --- | --- |
| `auto_trust` | zuis records the trust of each bot's home in the agent's own file before each start (`CLAUDE-4`, `GROK-3`) | `false` |

- One switch for every bot, local and `docker`. It takes effect at the next start of a bot.
- A home is always empty when zuis makes it (`home_not_empty`, `SERVER-4`), so nothing of a stranger
  is in it on the first day. Only the home is recorded, never a folder above it.
- For a `docker` bot the file is in its volume, and the runner writes it (`bot.prepare`,
  `RUNNER-1`). For a local bot it is the user's own file.
- Turning it off removes no trust that was given (`CORE-16`).

## Profile edit

- Only a stored profile can be edited. A built-in or `config.toml` one is `profile_read_only`.
- The name and the kind cannot change, since bots depend on them (`invalid_request`). The profile
  passes the checks of `CORE-8`.
- An edit without `command` keeps the command, which is never sent to the browser.
- A copy is a create that names `copy_command_from`: the new profile takes that profile's command,
  of any source. A profile of another kind is refused (`invalid_request`), since its command cannot
  fit; the create then names its own command.
- A running bot keeps what it started with. The answer names the bots that use the profile; the
  change holds from their next start.
- A new field, `while_working`, `queue` or `steer`, `queue` by default, is the default mode of a
  send (`CORE-14`). It is also a field of `config.toml` (`SERVER-9`). A profile whose kind cannot
  steer may say `steer`, and its messages wait. Like the rest of the profile, it holds from the
  next start: a bot's record keeps the `while_working` it was started with.

The pages for these are in `CORE-16`.

## The address of zuisd

At every start, also with auth off, zuisd writes its address to `node/state/url`, beside the client
file and by the same rules (`SERVER-5`): one line, the address as the machine itself reaches it
(`CORE-8`). `zuis` takes the address from `--url`, then `ZUIS_URL`, then this file under
`ZUIS_HOME`, then `http://127.0.0.1:7420`. So only `ZUIS_HOME` is needed. A file left by a zuisd
that no longer runs gives exit 3, as today, and the message names the file.

## home_not_empty

The refusal names the folder, says that it may be the home of a removed bot, and gives the choices:
another name, `--home`, or moving the folder away. zuis deletes nothing (`PRN-10`). Proposed text:
`<path> exists and is not empty. It may be the home of a removed bot: use another name, give --home,
or move the folder away.`

## An old zuis and a new zuisd, and the other way

- `zuis` 0.7 with zuisd 0.8: a send without a mode takes the bot's default. A send to a bot that
  does not run is refused as before. `queued`, for a busy bot, is an outcome it does not know, so it
  exits 4 and
  says the message may not have arrived (`PRN-9`). A bot that is told so may send the message again,
  and then it arrives twice. So `zuis` is updated together with zuisd, and the release notes say so.
  It needs `ZUIS_URL` as before. `zuis logs` skips `queued` and prints `cancelled` as it came
  (`CLI-2`).
- `zuis` 0.8 with zuisd 0.7: it sends `mode` only when a flag asks for one, and zuisd 0.7 refuses
  that field (`invalid_request`, `PRN-9`); `zuis` then says that zuisd is older than 0.8. Without a
  flag the send works as in 0.7, with `bot_working` and its hint. `zuis interrupt` works. `zuis
  ready` and `zuis queue` get 404 and say that zuisd 0.8 is needed. Without the address file, the
  default address is used.
- The runner and its image must be of zuisd's own version (`RUNNER-1`), so the image is built again.
- The web page is served by zuisd and is always of its version.

## Changes to other specs

- `SERVER-1`: the routes and codes above. `bot_working` and `bot_busy` no longer come from a send.
- `SERVER-2`: the tables above.
- `SERVER-3`: `node/state/` also holds `url`.
- `SERVER-4`: the text of `home_not_empty`.
- `SERVER-5`, Audit: the row of a send names its mode when it is not `queue`, and the row of an
  interrupt names the bot that asked, so an interrupt by a bot is seen (Proposed).
- `SERVER-6`: the states and the reading above; `queued` is no longer written.
- `SERVER-9`: `config.toml` profiles take `while_working`.
- `CORE-8`, Where profiles come from: "There is no edit." becomes "A stored profile can be edited,
  except its name and kind (`SERVER-11`)."
- `CLI-1`: `send <name> <text> [--queue | --steer | --now]` exits 0 for `queued` and prints
  its place, what it waits for, and `If the bot stops first, the message is cancelled; see zuis
  logs.` New: `interrupt <name>`, `ready <name> [--clear]`, `queue <name>`, `queue rm <name> <id>`
  (Proposed). `stop` prints the number of waiting messages it cancelled, and so does a start that
  cancelled what an earlier run left. The hint of `bot_working` goes. `zuis` takes the address as
  above. In a container, `send` and `interrupt` work; any other command is refused before anything
  is sent, as in 0.7.
- `CLI-3`: the client file is read from `ZUIS_HOME`, and so is the address.
- `CLI-4`, the start text stays as in 0.7, but for one line: "If zuis says the other bot is busy
  (bot_working), wait and send again later." becomes "A message to a busy bot waits in its queue:
  zuis send says queued. Do not send it again."
- `CLI-4`, `zuis guide messages`: "bot_working means the bot is busy with a turn. Wait a little and
  send again." becomes "queued means the bot is busy: the message is typed when it is ready. Do
  not send it again. If the bot stops first, the message is cancelled; see zuis logs."
- `RUNNER-1`, A send from the bot: the runner's socket also takes `POST /v1/bots/{name}/interrupt`,
  and `bot.send` carries `mode`. One new request of the runner, `bot.interrupt { to }`, which the
  node runs with the bot of the connection as the one who asked. Anything else stays 403. "There
  `zuis` can only send" in `CLI-1` changes the same way. The sentence on `bot.prepare` "it sets no
  folder trust (`PRN-3`, `PRN-14`)" becomes "with auto trust on, it also records the trust of the
  home (`SERVER-11`)". "Nothing is queued: 0.7 writes no `queued` row either." becomes "The message
  waits in the queue (`CORE-14`)."
- `PRN-14`, What follows, a new point: "zuis may record the trust of a bot's own home in the
  provider's file, such as `hasTrustDialogAccepted` in Claude Code's `.claude.json` or Grok's
  `trusted_folders.toml`, only when the user turned on auto trust: then the user has answered
  beforehand (`PRN-3`)."
- `PRN-3`, Where it stops, a new point: "With auto trust on, the user has answered the trust
  question beforehand: zuis records the answer in the agent's own file before the agent starts, and
  still types nothing into the question."
