---
title: Screens, steer and trust of Claude Code
status: draft
follows: [PRN-3, PRN-10, PRN-14]
---

Measured on Claude Code 2.1.358 with Herdr 0.9.5. The screen texts are what was seen; a later
version may word them otherwise.

## Screens

Herdr reports Claude Code idle at its sign-in screens and at the Rewind screens. So the kind reads
the screen when the hint is idle or blocked (`CORE-15`).

| Screen | Seen by | Hint | `waiting_for` |
| --- | --- | --- | --- |
| trust | `Trust this folder?` or `Trust this repository?`, `❯ No, exit` | blocked | `trust` |
| first run | `Let's get started.` or `Choose the text style` | idle | `sign_in` |
| sign-in | `Select login method:`, then `Paste code here if prompted` | idle | `sign_in` |
| signed out, at the box | `Not logged in · run /login` | idle | `sign_in` |
| permission card | `Do you want to proceed?`, `❯ 1. Yes`, `esc to cancel` | blocked | `permission` |
| Rewind list | `Rewind`, `↑/↓ to navigate · enter to continue · esc to cancel` | idle | `picker` |
| Rewind confirm | `Restore to the point before you sent this message:`, `enter to confirm · esc to go back` | idle | `picker` |
| a draft | text in the box that is not a suggestion (below) | idle | `draft` |
| a line waiting in Claude Code's queue | `Queued · ctrl+enter to send now` | working | none: no blocker |

- Text typed at the trust question quits Claude Code: Enter takes its default, `No, exit`.
- On the permission card the answer chosen first is yes, so a stray Enter allows the step.
  `Escape` there rejects it. zuis presses nothing at a card.

### Working

The screen shows `esc to interrupt` within 0.05 s of a message; the hint follows up to 0.32 s
later (the most measured). So `esc to interrupt` on the screen makes the bot `working`, over an
idle hint. `ready` counts only when two looks at least 0.3 seconds apart say so (Proposed), for
both kinds (`CORE-15`).

### Draft or suggestion

Claude Code shows a grey suggestion after `❯` in an empty box. zuis reads the input line of the
pane with its styles:

- All the text after `❯` is dim: a suggestion, and the box counts as empty.
- Anything else is a draft, such as text with no style or with a colour.
- Dim is the style parameter `2` on its own. The `2` inside `38;2;r;g;b` is a colour, not dim:
  coloured text, such as a keyword, is a draft.
- In shell mode the line begins with `!` and has no `❯`: a draft.

zuis does not turn suggestions off: they are the user's setting.

## Steer

Claude Code can steer, without a receipt (`CORE-14`). Text with Enter typed while it works is
queued by Claude Code itself and read at its next step, or as the next turn when no step is left.
zuis types it as any message and never presses anything in Claude Code's own queue, such as
`ctrl+enter`. It needs nothing from the `Queued` hint.

A steer can change the turn: a queued line moved a running shell command of 20 seconds to the
background after about 2 seconds, and the model is told so and may go on without it. Shorter
commands were not moved. This goes in `docs/limitations.md`.

## After an interrupt

The interrupt key is `Escape` (`CLAUDE-2`). Escape before any output brings the old prompt back
into the input box, and the next text is glued to it (4 times of 4).

**The clear key is `C-c`**: one `C-c` right after the interrupt empties the box, and the next
message arrives alone. Measured 45 of 45 with the box empty, with the old prompt in it, or with a
suggestion showing, and 20 of 20 with a steered line in it. A suggestion stays after it; it is
no text. Rules:

- One `C-c` per clean-up, and only when the box holds text.
- Never two within 3 seconds: a second one within 0.7 s quits Claude Code.
- `C-c` does not close the Rewind list or a permission card.

### A steered line and Send now

The two cases of a line that zuis steered into the turn. The numbers are measurements, not a
promise: Send now tries to stop the line, and it may still run (`CORE-14`).

| The line | After the first `Escape` | Then |
| --- | --- | --- |
| still waits in Claude Code's queue | the line starts at once; the bot stays `working` | still working 1 second later: `Escape` once more. The bot is ready, and the line is back in the box: one `C-c`, then type |
| has joined the turn before Claude Code wrote anything | nothing runs; the bot is idle, and the box holds the old prompt and the line | no second key; one `C-c`, then type |

- No moment of `ready` was seen between the first `Escape` and the start of a waiting line
  (18 tries watched about every millisecond).
- Which of the two happens does not depend on a time that zuis can use: a line sent 0.3 to 1.6 s
  after the task joined in some tries and waited in others.
- After a plain Stop, a waiting line runs, and a line that had joined is cut off.

## Make ready

One step at a time, with a look between (`CORE-15`):

- At the Rewind list: one `Escape`.
- At the Rewind confirm: `Escape` twice, since the first goes back to the list.
- With a draft: one `C-c`, once the request says to clear text.

## Trust by file

With auto trust on (`SERVER-11`), before each start zuis records the trust of the bot's home in
the settings file that `CLAUDE-3` picks: `projects["<home>"].hasTrustDialogAccepted` set to `true`.
The home is a git repository of its own (`SERVER-4`), so it is the folder Claude Code asks about.

- It writes only when the entry is missing or not `true`, keeps every other key, and replaces the
  file in one step.
- In a local bot's file, which is the user's own and which a running Claude Code also rewrites,
  it sets nothing else. A write of Claude Code between zuis's read and its replace would be lost,
  so zuis reads the file again right before the replace and gives up when it changed (Proposed).
  The onboarding stays as `DOCKER-3` says, for a `docker` bot only.
- A file it cannot read, or a write that fails, leaves the file as it was. The bot starts and asks.
- Measured: on a fresh config that is not signed in, Claude Code shows the first-run screens
  before it would ask, and with `hasCompletedOnboarding` set too it does not ask. What must hold
  for a `docker` bot that signs in in its terminal: after the sign-in it is not asked (Proposed,
  not measured signed in).

## Changes to other specs

- `CORE-3`: Claude Code reads the screen as above.
- `DOCKER-3`, Handing in the credential: "Trusting a folder stays the user's answer (`PRN-3`)."
  becomes "zuis sets the trust of the home only when the user turned on auto trust (`SERVER-11`,
  `CLAUDE-4`)."
- `docs/limitations.md`: the steer that moves a long command to the background, and the steered
  line that Send now, or a plain Stop, cuts off, or that may still run (`CORE-14`).
