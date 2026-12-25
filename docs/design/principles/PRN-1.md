---
title: A message goes only to a ready agent
status: active
---

**zuis types a message only when it can tell that the agent is ready to read one.**

## Why

Text typed into a terminal is read by whatever is in front of it. At a question it picks an
answer. While an agent starts, it can be lost or land on a dialog that has not been reported yet.

## What follows

- When zuis cannot tell, it refuses and nothing is written.
- Ready needs three things at once: the expected process, the agent name the engine reports, and
  an idle hint. A hint alone is not enough, because it can stay idle after the agent has exited.
- A blocked, working, unknown or missing agent gets no message. The caller gets an error code.
- An engine that cannot name the agent or give a hint cannot receive messages.

## Where it stops

Keys skip the readiness check, because keys are how a person answers a dialog. The exit command
of a stop is typed at a ready or a working agent.
