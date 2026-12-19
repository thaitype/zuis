---
title: Nothing is typed before the pane is checked
status: active
---

**Before every write, zuis finds the bot's pane again and checks what runs in it.**

## Why

A terminal pane does not care who reads it. When an agent has exited, the shell behind it runs
whatever is typed. Engines also give old pane ids to new panes, so a stored id can point at
someone else's pane.

## What follows

- A bot is found by a label that zuis made, never by a stored pane id.
- A message or a key goes in only if the expected process is in the foreground.
- A start types its command only into a pane that holds nothing but a shell.
- No pane, or two panes with the label, means nothing is written.

## Where it stops

The check and the write are two requests. An agent that exits in the moment between them still
leaves the text to the shell.
