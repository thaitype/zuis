---
title: Screens, steer and trust of Grok
status: draft
follows: [PRN-3, PRN-10, PRN-14]
---

Measured on Grok 2.0.25 (`--minimal`) with Herdr 0.9.5. The screen texts are what was seen; a
later version may word them otherwise.

## Screens

Grok's screen already decides its reason (`CORE-3`). 0.8 names what it waits for.

| Screen | Seen by | Hint | `waiting_for` |
| --- | --- | --- | --- |
| trust | `Do you trust the contents of this directory?`, `Enter or y to trust · n or Esc to quit` | idle | `trust` |
| sign-in | `Choose a sign-in method`, `Continue signed out Esc`, `Quit Ctrl+q` | idle | `sign_in` |
| permission card | `Yes, proceed` chosen first, `No, reject (type to add feedback)`, `Always allow:` | blocked | `permission` |
| Rewind list | `Rewind to which turn?` | idle or done | `picker` |
| Rewind confirm | `Rewind conversation to “…”?`, `y (●) Yes`, `n (○) No` | blocked | `picker` |
| a draft | text in the composer | idle | `draft` |

- At the trust question, Enter trusts the folder and the typed text is lost.
- At the Rewind list, typed text does not appear, and Enter opens the confirm, where `y` rewinds.
- On the permission card the answer chosen first is yes, so a stray Enter allows the step, and
  `C-c` rejects it. zuis presses nothing at a card. At the sign-in, `Escape` goes on signed out;
  zuis presses nothing there either.

### Working

The hint of Herdr never leaves idle while Grok works: only the spinner on the screen, a braille
character and a space, says so. It shows within 0.44 s of a message (the most measured), and it
can vanish for some 10 ms while the screen is drawn again. So one look without it does not mean
ready: `ready` counts only when two looks at least 0.3 seconds apart say so (Proposed, `CORE-15`).

## Grok's own queue

An Enter on an empty composer sends the first line of Grok's own queue at once, cancelling the
turn. So zuis never presses a lone Enter: typed text always goes with its Enter in one input
(`CORE-9`).

## Steer

Grok steers only when its own option is set, in the `config.toml` of its config directory
(`CORE-6`):

```toml
[ui]
follow_up_behavior = "steer"
```

Without it, Grok holds text typed during a turn until the turn ends, where zuis cannot see it, so a
`steer` waits in zuis's queue instead (`CORE-14`). zuis reads the option at each start of the bot,
through the runtime (`CORE-13`). A running Grok does not see a change of the option, so the value
read at the start holds for the whole run. zuis never changes it in the user's own folder, and does
not set it for a `docker` bot either in 0.8. With the option set, a line typed during a turn was
read in the same turn 9 times of 10, once as the next turn, and never lost.

## After an interrupt

The interrupt key is `C-c` (`GROK-2`). A message typed after it is its own prompt, not glued to the
old one (7 times of 7), so there is nothing to clear. The model still sees the cancelled prompt.

A line that zuis steered into the turn runs at once after the first `C-c`, as its own turn. In
Send now, when zuis steered since the bot was last seen ready and the spinner still shows
2 seconds after the first `C-c`, zuis presses `C-c` once more: it stops the line's turn, and Grok
stays (10 of 10). Earlier than that it did nothing (5 tries). A second `C-c` quits Grok only at an
idle composer, so it goes only to a bot seen working, and only once. The numbers are measurements,
not a promise: the line may still run (`CORE-14`).

## Make ready

- At `Rewind to which turn?`: one `Escape`.
- At `Rewind conversation to “…”?`: one `Escape`, which closes it without a rewind, as Make ready
  does for Claude Code's confirm.
- With a draft: two `Escape`, which stash it (`Draft stashed. Press Ctrl+s again to restore it.`),
  so the text is not lost. Proposed.
- One step at a time, with a look between (`CORE-15`). Never `C-c` at an idle composer: a second
  one quits Grok.

## Trust by file

With auto trust on (`SERVER-11`), before each start zuis records the bot's home in
`trusted_folders.toml` of the config directory:

```toml
[folders."<home>"]
trusted = true
decided_at = <seconds since 1970>
```

- Grok names the root of the git repository, and a trusted parent does not cover a git repository
  inside it. The home is a git repository of its own (`SERVER-4`), so the home is recorded itself.
- It writes only when the entry is missing, keeps every other entry, and replaces the file in one
  step. A file it cannot read, or a write that fails, leaves the file as it was. The bot starts and
  asks.

## Changes to other specs

- `CORE-3`, Reason, the Grok sentence: its picker and a draft in its composer are `blocked`, with
  `waiting_for`.
