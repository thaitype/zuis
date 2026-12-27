---
title: A bot runs in a runtime that its node owns
status: active
---

**A node reaches each of its bots through one Runtime adapter. A bot runs in exactly one runtime,
chosen when the bot is made.**

## Why

A bot can run in more than one kind of place: a terminal on the node's own machine, a container,
later perhaps elsewhere. If every part of zuis knew about every kind of place, each new one would
touch them all. With one adapter, the rest of the node sees one interface, and a control plane
above the nodes sees nodes only.

## What follows

- The layers are node, Runtime adapter, Runtime (where a bot runs) and bot. The adapter belongs
  to the node.
- A control plane talks to nodes only. It has nothing to do with runtimes.
- The runtime is chosen per bot, when the bot is made. The profile still picks the agent.
- The rest of the node, from the core to the HTTP routes, the send log and auth, does not know
  which runtime a bot is in (`CORE-11`).
- A runtime away from the node's own files and terminal is reached through a runner inside it,
  one in each container or pod, which only does what the node asks (`RUNNER-1`). In 0.7 a container
  holds one bot (`PRN-13`). There is no shared disk.
- The Local runtime keeps the direct path: the terminal and the disk of the node's machine, and no
  runner.
- A hosted sandbox provider is one more kind of Runtime: the adapter is where it would join.

## Where it stops

- "Runtime" says where a bot runs, not how safe it is. Sandboxing is a property of some runtimes.
  The Local runtime is not sandboxed.
- Every bot shows whether its runtime is sandboxed, so that nobody has to guess (`CORE-12`).
- A runtime is not a security boundary unless its own spec says what it keeps apart.
