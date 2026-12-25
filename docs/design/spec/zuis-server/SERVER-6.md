---
title: The send log
status: draft
follows: [PRN-11]
---

The send log `logs` records every message zuisd is asked to give a bot, with who sent it and
what became of it. It is one append-only table in `zuis.db`, made by its own numbered schema file
(`SERVER-2`). No code changes or removes a row.

## What is recorded

A row is written for a send (`POST /v1/bots/{name}/messages`) and for a start that carries a
message, once the bot exists and the text passes step 2 of the send gate (`CORE-4`). A refusal
before that writes no row. Keys, resizes and interrupts write none; `audit_log` keeps them as
before, and it still never holds text (`SERVER-5`).

There is one row per message, written when its state is known. A write to the log that fails is
logged, and the delivery goes on as if it had not been tried.

| Column | Holds |
| --- | --- |
| `id` | `AUTOINCREMENT`, never reused; there may be gaps |
| `ts` | the time in UTC, RFC 3339 with 9 decimals, such as `2026-12-25T10:00:00.000000000Z` |
| `via`, `actor` | the sender, as in `audit_log` (`SERVER-5`) |
| `from_bot` | the bot name the sender gave, or none |
| `bot` | the bot's name |
| `text` | the text after cleaning (`CORE-4`), which is what the bot is given |
| `state` | what became of it |
| `error` | the error code of a `failed` message, else none |
| `ref` | the sender's `ref`, or none |

| State | Means |
| --- | --- |
| `delivered` | the outcome `delivered` of `CORE-4` |
| `uncertain` | the outcome `uncertain` of `CORE-4` |
| `failed` | refused after step 2, or the engine failed; `error` says how |
| `queued` | known, and never written by 0.6 |

`state` has no `CHECK` constraint. A reader skips a row whose state it does not know, and logs that
once.

`ref` is optional on a send and on a start's message. It matches
`^[A-Za-z0-9][A-Za-z0-9._:/-]{0,63}$`, else the request is `invalid_request`. It only ties
messages together: it grants nothing and is not checked against anything.

`from_bot` is a label: zuisd puts the bot's name in the bot's environment, the CLI sends it, and
zuisd records it as given. It is not proof of who sent the message. A later version may add a
verified sender, which replaces the label when it is set.

Every start puts `ZUIS_BOT=<bot name>` in the bot's environment (`CORE-8`). `from_bot` is
optional on a send and on a start's message. It matches the pattern of a bot name (`CORE-2`), else
the request is `invalid_request`, and it is not checked against the bots there are.

A row has one kind of sender:

| Kind | Rows |
| --- | --- |
| `bot` | `from_bot` is set |
| `person` | no `from_bot`, and `via` is `web-password`, `web-oidc` or `none` (auth off) |
| `program` | no `from_bot`, and `via` is `client-local` or `client-oidc` |

The table has a random UUID epoch in a table of one row, `logs_epoch`, made by the same schema
file. A new database, or one upgraded from 0.5, gets a new epoch. The epoch tells a reader that the
ids it holds belong to another log.

## Size

A row is never deleted. `ZUIS_LOGS_WARN_SIZE` (`SERVER-3`) sets a size for `zuis.db`. At each
insert zuisd computes the size of the database as `page_count` times `page_size`; while it is over
the size, zuisd logs one warning line per insert, with the size and the limit. Nothing is deleted.

## Reading

`GET /v1/logs` reads the send log. Every reader pages through it the same way.

| Parameter | Meaning |
| --- | --- |
| `after` | rows after this cursor, the oldest first; a cursor is a `next` |
| `before` | the newest rows before this `id`, or `latest` for the newest page |
| `limit` | 1 to 1000, 50 by default |
| `epoch` | the epoch the reader holds; a wrong one is 409 `logs_reset` |
| `bot`, `from_bot`, `state`, `ref` | that value exactly |
| `sender` | one or more kinds of sender, `person`, `program` and `bot`, joined by commas; a row of any of them matches; an empty or unknown kind is `invalid_request` |
| `q` | a part of the text; ASCII letters match in either case |
| `since`, `until` | RFC 3339 times; `since` is included, `until` is not |

`after` and `before` together are `invalid_request`. Without either the answer is that of
`before=latest`. The filters are joined with AND. A 409 has the current epoch in `detail`.

The answer is `{"epoch", "entries", "has_more", "next"}`. `entries` are in ascending `id`, always,
also for `before`. `has_more` says whether more rows match in the direction asked. `next` is the
cursor to pass as `after` for what comes after the last entry. It is there on an empty page too,
and a reader does not take it apart. An entry has the columns of its row; `from_bot`, `error` and
`ref` are `null` when the row has none.

Rows are written one at a time, so the order of `id` is the order in which they become readable,
and a reader that keeps passing `after` misses none.

Readers:

- The web UI has a page `/logs` across bots, with the filters `bot`, `from_bot`, the kinds of
  sender, and "Bot messages only" (`sender=person,bot`). A switch folds or hides the messages from
  bot to bot among the rows it has loaded; the server has no filter for it. It is opened from the account menu, and from a bot page filtered to that
  bot. It reads `before=latest`, then polls with `after` every 10 seconds, and shows the newest
  entry first.
- `zuis logs` (`CLI-1`) reads the same way, and polls every 500 ms with `--follow`.
- On 409 both start again from `before=latest` with the new epoch.

Text is stored as the bot is given it. Nothing in it is masked.
