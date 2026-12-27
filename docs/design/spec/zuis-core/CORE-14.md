---
title: Send modes and the queue
status: draft
follows: [PRN-1, PRN-3, PRN-5, PRN-9, PRN-10]
---

A send has a mode: `queue`, `steer` or `now`. Each bot has one queue in zuisd, where a
message waits until the bot can take it. The queue has no limit, and it is kept in the database
(`SERVER-11`), so it survives a restart of zuisd. The routes are in `SERVER-11`, and what a bot
waits for is in `CORE-15`.

## The run

A message waits only in the run it was sent in. A run begins with a start that types the agent's
command, and ends with a stop, a restart, a start that fails, or when the agent is seen gone by
itself.

- **The agent is gone** when the engine answered and the reason is `not_running` or `missing`
  (`CORE-3`), or the runtime says `gone`, in two looks at least 5 seconds apart (Proposed). A
  single look can be wrong, such as while the agent has an editor open in front of it. Between the
  two looks a send is refused, and nothing is typed or cancelled. It is safe to send it again; this
  goes in `docs/limitations.md`.
- **While a bot starts,** its agent is not there yet, and that is no end. `not_running` and
  `missing` end a run only after the agent was seen running in it. This does not rest on the memory
  of zuisd: a bot whose start succeeded counts as seen, also after zuisd restarts. Only after
  `start_timeout` it does not, until it is seen. A start that fails ends the run; a start that only
  timed out does not.
- **No end:** the engine or a runner does not answer, or zuisd restarts. The messages wait.

## Which sends wait and which are refused

| The bot | A send, in every mode |
| --- | --- |
| never started, or stopped | refused, `bot_not_started` |
| its agent is gone by itself | refused, `bot_not_running` or `bot_missing` |
| more than one pane has its label | refused, `bot_ambiguous`, since such a wait may never end |
| ready, and nothing waits | typed now |
| working, blocked or not ready (`CORE-15`), or messages wait | waits |
| `unavailable` or `unknown` | waits |
| being started, also at its first start | waits, behind the start's own message |

Messages that already wait when a second pane gets the label stay, and say what they wait for: a
person can close the second pane, delete them, or stop the bot.

A send during a first start waits although the bot has no `started` record yet: the queue does not
need the record of the bot. The start's own message is typed before it. When that start fails, the
messages go to the send log as `cancelled`, `bot_stopped`.

A refused send stores nothing in the queue, and is recorded in the send log as in 0.7
(`SERVER-6`). So at a start nothing waits to be typed, and a start with a message works as in 0.7
(`CORE-6`).

## The modes

| Mode | Bot ready | Bot working | Bot not ready |
| --- | --- | --- | --- |
| `queue` | typed now | waits | waits |
| `steer` | typed now | typed into the turn if the kind can steer, else waits | waits |
| `now` | typed now | the turn is ended, then typed when ready | waits at the head |

- **Order.** A bot's queue is first in, first out. A `queue` message never passes a message that
  waits: to a ready bot with messages waiting, it waits at the end. A `steer` message passes them
  only while it is typed into a working turn, and a `now` message waits at the head, behind
  earlier `now` messages only.
- **One message, one turn.** Messages that wait are never joined into one input.
- **The default.** A send without a mode takes `while_working` of the profile the bot was started
  with, `queue` or `steer` (`SERVER-11`). `now` is never a default, since every message
  would then stop the bot's work.
- **Steer** is typed only while the reason is `working` (`CORE-3`), never at a permission card,
  trust, sign-in or picker, which are not `working`. Whether a kind can steer is a capability of
  the kind and its settings: Claude Code can (`CLAUDE-4`), Grok only with its own option set
  (`GROK-3`). A `steer` that cannot be typed waits as a `queue` message, and the answer says so.
  zuis never reads or changes the agent's own queue.
- **Capabilities.** A kind says whether it can steer, and whether it can tell that the text
  arrived. Both kinds of 0.8 can steer without a receipt. An engine that gives a receipt fits
  later with the same three modes.
- **Who may use them.** Every sender may use every mode: a person, a program, a local bot and a bot
  in a container (`SERVER-11`). Who may do what is a later topic.

## The answer of a send

A send that is not refused answers with one of three outcomes:

- `delivered` or `uncertain`, as in `CORE-4`, when it was typed now. A steer is `delivered` too:
  written to the terminal (`PRN-5`).
- `queued`, with the id of the message, its place (1 is next) and what it waits for, `waiting_for`
  (`CORE-15`).

The answer also says the mode the message took. `bot_working` is no longer an error of a send. The
size limit, the cleaning and the sender tag stay as in `CORE-4`. A client of 0.7 treats `queued` as
unsure (`PRN-9`).

A sender told `queued` is not told again. So `zuis send` says with it: `If the bot stops first, the
message is cancelled; see zuis logs.`

## The states of a message

A message in the queue is `waiting` or `sending`. When its fate is known, it leaves the queue and
one row goes to the send log, in the same transaction: `delivered`, `uncertain`, `failed` or
`cancelled`. A `cancelled` row has a reason: `deleted`, `bot_stopped` or `bot_removed`
(`SERVER-11`).

| From | To | When |
| --- | --- | --- |
| (sent) | `waiting` | the bot runs, or is being started, and the message could not be typed now |
| `waiting` | `sending` | the bot's worker takes it (below); stored before the first byte is typed |
| `sending` | `delivered` | the engine took the text and the Enter |
| `sending` | `uncertain` | the engine's answer was lost, or zuisd died while it was `sending`, or the run ended while it was being typed |
| `sending` | `waiting` | the engine certainly took nothing, such as no pane, and the run goes on; it goes back to the head. After three times in a row it is `failed`, with the error |
| `waiting` | `cancelled`, `bot_stopped` | the run ended: a stop, a restart, a start that failed, or the agent gone by itself |
| `waiting` | `cancelled`, `deleted` | a person deleted it, alone or with Delete all |
| `waiting` | `cancelled`, `bot_removed` | the bot was removed |

What happens when:

- **The agent exits by itself.** Once the second look sees it gone (above), every `waiting`
  message is `cancelled`, `bot_stopped`.
- **The engine or the runner does not answer.** No end: the messages wait, and say what for.
- **zuisd dies.** No end. A `sending` message becomes `uncertain` at the next start and is not typed
  again (`PRN-5`). A `waiting` one waits on while the agent still runs. If the agent ended while
  zuisd was down, the next start of the bot cancels what that run left before it takes new
  messages, and its answer says how many.
- **The bot is stopped while a message is `sending`.** The stop waits for that delivery to end,
  since the delivery holds the bot's lock (below). The message has its outcome; then the stop
  cancels every `waiting` one, and its answer gives their number.
- **A restart**, a stop and then a start, ends the run: every `waiting` message is cancelled before
  the start.
- **The bot is removed.** Every `waiting` message is `cancelled`, `bot_removed`.
- **A send while the bot is being started.** It waits, and is typed once the agent is ready.
- **A start that fails** (`start_failed`, `continue_failed`): the messages sent during it are
  `cancelled`, `bot_stopped`. After `start_timeout` the record is `started` (`CORE-6`), and they
  wait.
- **The profile is edited.** A running bot keeps the default mode it started with. Messages
  already queued keep their mode.
- **The kind changes.** It cannot: a start must use a profile of the bot's kind (`CORE-6`).

A message keeps what it was sent with: the text after cleaning, the sender (`via`, `actor`,
`from_bot`, `SERVER-6`), the mode and the time it was queued. It can be deleted and moved while
it is `waiting`, never while it is `sending`. Its text cannot be changed, because the send log must
say what the sender sent.

A message that waited is cancelled when the bot stops, and its sender is not told. This goes in
`docs/limitations.md`.

## The worker of a bot

Each bot with messages waiting has one worker in zuisd. It types one message at a time:

1. The head of the queue is `waiting`.
2. The bot's lock is taken. If it is held, the worker tries again at its next look.
3. The reason is `ready`, by the screen of the kind as well (`CORE-15`). Otherwise the lock is let
   go and the message waits, saying what for. An agent gone ends the run, as above.
4. Exactly one pane has the label and the expected process is in front (`PRN-2`).
5. The head becomes `sending`, and this is stored.
6. The text, with its sender tag (`CORE-4`), is typed as one input with Enter.
7. The outcome is stored as above, and the lock is let go.

The worker looks when a message is queued, when the bot's reason changes, and at least every
500 ms while messages wait (Proposed). After a delivery, the next message is typed only once the
bot has been seen not ready since, or has been ready for 2 seconds, so that a second message does
not land in the turn the first one began. The 2 seconds rest on a measure: a message just typed
showed as work on the screen after 0.05 s at most for Claude Code and 0.44 s at most for Grok, on a
machine without load. They leave room for a machine under load.

What must hold: a message at the head never waits longer than one look and that gap while the bot
is ready.

## The lock

The bot's lock of `CORE-4` is held for one delivery at a time, steps 2 to 7, never while a whole
queue empties. So a stop, a start, keys or Make ready can come between two messages.

A send no longer waits for the lock and is never refused with `bot_busy`. It is typed now only if
it gets the lock at once, no message waits and the bot is ready; it checks the queue again under
the lock. Otherwise it is queued. `bot_busy` stays for a start during a start (`CORE-6`) and for
Make ready during a delivery (`CORE-15`).

## After an interrupt

After a Stop on the web page, or `zuis interrupt`, the queue goes on: the next message is typed
when the bot is ready. The old prompt that the interrupt brought back is cleared first, since zuis
caused it (`CORE-15`). Who wants the bot to rest deletes the waiting messages, or stops the bot.

A plain Stop, or `zuis interrupt`, presses the interrupt key once. A line that was steered into the
turn then runs if it still waited in the agent, and is cut off if it had joined the turn early
(`CLAUDE-4`). Both go in `docs/limitations.md`.

## Send now

1. The message goes to the head of the queue, behind earlier `now` messages only.
2. Under the bot's lock: a ready bot is typed to now, as in the worker's steps 4 to 7.
3. A working bot is given the interrupt key of its kind (`CORE-5`). zuis then waits for `ready`
   for 10 seconds (Proposed). It clears the old prompt that its own interrupt brought back
   (`CORE-15`), checks that the input box is empty, and types.
4. A steered line is part of the turn it was steered into, so Send now tries to stop it too. This
   is not guaranteed. zuis steered into that turn when it typed a steer since the bot was last seen
   ready. Then, after the first key:
   - **The bot is idle:** the line had joined the turn and is in the box. No second key: zuis
     clears the box (`CORE-15`) and types.
   - **The bot is still working** 1 second later for Claude Code, 2 seconds later for Grok: the
     line runs. zuis presses the interrupt key once more, then clears the box and types. If the bot
     is not ready then, the message waits at the head, first in line.
   - The second key goes only to a bot seen working on its screen, never at a card or an empty box,
     and only once. At an idle composer it would quit Grok.
   - If zuis did not steer into that turn, the line is one a person typed in the terminal. zuis
     does not stop it, and the message waits at the head.
   - zuis never edits the agent's own queue, and needs nothing from its `Queued` hint.
5. A bot that is blocked or not ready is given no key, since Escape at a permission card would
   answer it (`PRN-3`). The message waits at the head.
6. If `ready` does not come in time, the message waits at the head and says what for. It is
   never typed blindly.

The send answers once the message was typed or has been left at the head, `queued`, so after at
most the waits of steps 3 and 4.

A steered line may still run after Send now, or be cut off, or never be acted on. Its row stays
`delivered`, and its text is in the send log. A line after a plain Stop may be cut off too, when it
had joined the turn early. This goes in `docs/limitations.md`.

## On the web page

- The composer grows with its text to about 40% of the page's height, then scrolls. After a send
  it goes back to two lines.
- The Send button sends with the bot's default. A menu beside it has the other of `queue` and
  `steer`, and Send now, the `now` mode. It has one label in every state. While the bot waits for
  an answer or is not ready, its text says that the message waits first in line and nothing is
  stopped.
- Beside the composer is a stop of the turn (the interrupt). Stopping the bot itself moves to the
  menu of the bot, as Stop bot.
- When messages wait, the question of Stop bot, and of a restart, also says `3 waiting messages are
  cancelled. Their text stays in Logs.`
- The page of a bot that does not run says `3 waiting messages were not sent, because the bot
  stopped.`, with a link to Logs, also when nobody asked for the stop. It is read from the send
  log, the rows `cancelled` with `bot_stopped` since the bot's last start, and is gone at the next
  start, so zuis keeps no mark of what was seen.
- The page lists the waiting messages, each with its sender and what it waits for. Each can be
  deleted, and moved by dragging. Delete all deletes every waiting message, after a question.
- The chat adds no line about a stop, the queue or a steer: zuis cannot match a line of the
  transcript to a message of the send log for certain. A message from a bot has the name of its
  sender, as in `CORE-4`.
- The Logs page shows the waiting messages above the newest row, marked `queued`, and the mode of
  each message (`queue`, `steer` or `now`) and how long it waited. A cancelled message says why:
  `The bot stopped before this was sent.`, `Deleted from the queue. The bot did not get it.` or
  `The bot was removed before this was sent.` Who deleted it is in the audit log (`SERVER-5`).

## Changes to other specs

- `CORE-4`: a send passes steps 1, 2 and 4 when it arrives; step 1 refuses as before, and a bot
  being started counts as `started` for it. Steps 3 and 5 to 7 run when it is typed, now or by the
  worker. Step 3 no longer refuses with `bot_busy`. In step 6 `bot_working`, `bot_blocked` and
  `bot_not_ready` make the message wait; `bot_not_running`, `bot_missing` and `bot_ambiguous` still
  refuse a new send, the first two once the agent is gone by the rule of the run. The size limit,
  cleaning and the tag do not change.
- `CORE-5`, Interrupt: "After an interrupt the queue goes on; the old prompt it brought back is
  cleared first (`CORE-14`, `CORE-15`). An interrupt may carry `from_bot` (`SERVER-11`)."
- `CORE-6`, Start: "What an earlier run left waiting is cancelled first, and the answer says how
  many (`CORE-14`); a start that fails cancels the messages sent during it." Stop: "Every waiting
  message is cancelled; the answer gives their number." Remove: "Every waiting message is
  cancelled."
- `CORE-7`: `bot_working` is no longer returned by a send, and stays in the table for older
  clients. New codes are in `SERVER-11`.
- `PRN-1`, What follows, as approved: "A blocked, working or unknown agent gets no message typed:
  it waits in the bot's queue, and the caller is told so (`CORE-14`)." And: "A steer is typed into
  a working agent only when its kind takes text while it works; for that mode a working agent is
  ready to read one."
