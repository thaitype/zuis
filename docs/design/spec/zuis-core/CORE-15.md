---
title: Readiness, what a bot waits for, and making it ready
status: draft
follows: [PRN-1, PRN-3, PRN-10]
---

An agent can be idle by the engine's hint and still not ready for a message: at a sign-in, at a
picker, or with text in its input box. Text typed there is lost, glued to other text, or taken as
an answer. So each kind names the screens it knows (`CLAUDE-4`, `GROK-3`), and a message waits in
the queue (`CORE-14`) until the bot is ready.

## What a bot waits for

The six statuses and their mapping stay as in `CORE-3`. A started bot whose agent runs has one more
field, `waiting_for`, which is null when the bot is ready or working:

| `waiting_for` | Means | Who acts |
| --- | --- | --- |
| `trust` | the agent asks whether to trust the folder | the user, in the terminal, or auto trust (`SERVER-11`) |
| `sign_in` | the agent is not signed in, or shows its first-run screens | the user, in the terminal |
| `permission` | the agent asks to allow a step | the user, in the terminal |
| `picker` | a picker is open, such as Rewind | the user, or Make ready |
| `draft` | the input box holds text that zuis did not put there | the user, or Make ready |
| `other` | not ready, for a reason the kind does not name | the user |

A known screen that is not ready makes the reason `blocked`, whatever the hint says, so the status
is `blocked` (Proposed). The web page, `zuis ls` and the queue show `waiting_for`.

## Reading the screen

- A screen the kind knows as not ready wins over the engine's hint.
- Claude Code reads the screen only when the hint is idle or blocked (`CLAUDE-4`). A screen it does
  not know, with the hint idle, is `ready` as today, so that a new wording in an update of Claude
  Code does not stop every send.
- Grok keeps its rule: a screen it does not know is `unknown` (`CORE-3`).
- The screen also says when the agent works, sooner than the hint: Claude Code's `esc to
  interrupt`, Grok's spinner (`CLAUDE-4`, `GROK-3`). A busy screen is `working`, whatever the hint.
- `ready` counts only when two looks at least 0.3 seconds apart say so (Proposed). One look can
  miss a sign of work: Grok's spinner can vanish for some 10 ms, and a message just typed shows as
  work only after up to 0.44 s.

## Keys zuis presses by itself

zuis presses keys by itself only to undo what it did itself: the old prompt that comes back in the
input box after its own interrupt (`CLAUDE-4`). Text in the box may otherwise be a draft that a
person is typing in the terminal, and clearing it would destroy their work (`PRN-10`).

Whose text is it? zuis reads the box right before its own interrupt key. If the box was empty, or
held only a suggestion, then text in it after the key came back through zuis: the old prompt, or a
steered line that had joined the turn. It may be cleared. If the box held text before the key, that
text is a draft: zuis clears nothing, and the message waits with `draft`. zuis presses the kind's
clear key once and reads the screen again; if the box is not empty then, the message waits with
`draft` too.

The same holds for a second interrupt key in Send now: zuis presses it only to stop a line it
steered into the turn itself (`CORE-14`).

A picker or a draft that zuis did not cause makes the message wait. Nothing is pressed.

## Make ready

A person asks for it: the button on the bot's page, or `zuis ready <name>` (`SERVER-11`). Since a
person asks, it may close a picker and clear the input box, with the keys of the kind.

- It says before it clears text: a box with text is cleared only when the request says so, and
  otherwise the answer is `draft_present`, with the text.
- It never answers trust, sign-in or a permission card: those wait for the user, in the terminal.
  Closing a Rewind screen without a rewind is no answer, and it may do that (`CLAUDE-4`,
  `GROK-3`).
- It presses one step at a time, with a look between, so a key never lands on a screen it was not
  meant for.
- It takes the bot's lock, and during a delivery it is refused with `bot_busy`.
- It answers with what it did and the bot's `waiting_for` after it.
- Its keys are recorded in `audit_log` as keys are (`SERVER-5`).
- A sandboxed bot cannot ask for it: its socket takes only a send and an interrupt (`SERVER-11`).

## Changes to other specs

- `CORE-3`, Reason: "A kind may read the screen instead, and then the screen decides" gets: "Claude
  Code reads it when the hint is idle or blocked; a screen it knows as not ready is `blocked`, and
  one it does not know leaves the hint to decide (`CORE-15`)." The Grok sentence gets: "its picker
  and a draft in its composer are `blocked` too." A bot gains `waiting_for`.
- `PRN-3`, What follows: "A message to a blocked bot is refused." becomes "A message to a blocked
  bot waits in its queue; nothing is typed into the question (`CORE-14`)." Where it stops gets:
  "Make ready, which a person asks for, may close a picker and clear the input box. It answers no
  question (`CORE-15`)."
- `CLI-2`: `ls` prints a column `WAITS` with `waiting_for`, `-` when there is none.
