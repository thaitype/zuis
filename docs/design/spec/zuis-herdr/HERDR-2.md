---
title: Finding, opening and reusing a bot's pane
status: active
follows: [PRN-2]
---

A pane belongs to a bot if its label is exactly the bot's label. A pane that closes between the
list and the look is skipped.

With no such pane, a start makes a workspace in the bot's home without taking focus, labels its
pane and waits up to 5 seconds for a shell. If any of that fails, the new pane is closed.

With one such pane, the command is typed there only if nothing but a shell is in the foreground
and that shell is in the bot's home. Two panes are refused.

The command is typed with `pane.send_input`, followed by `Enter`.
