---
title: A sandbox can hold one bot or several
status: active
---

**A sandbox may hold one bot or several. 0.7 gives each container to one bot, and is designed so
that a container shared by several bots needs no migration later.**

## Why

The Local runtime is already a shared sandbox: all local bots share one machine and one OS user. A
container is a sandbox too, and a user may want several bots in one, at their own risk. Building
one bot per container first keeps 0.7 small; designing for sharing now keeps that later step from
moving homes or changing the database.

## What follows

- In 0.7, a `docker` container holds one bot (`DOCKER-1`).
- What a bot has inside a container sits where a second bot could sit beside it: the volume is the
  container user's `HOME`, with the layout of a node.
- A container has its own name and label, and the record keeps the name, so that a container can
  outlive its first bot.
- One runner serves a container, and every message names its bot (`RUNNER-1`).
- Tokens reach a container as files in a mounted folder, since a file can be added to a running
  container and a mount cannot.

## Where it stops

- Joining a container, and the lifecycle of a container with several bots, are designed, not built
  in 0.7 (`DOCKER-1`).
- Bots that share a sandbox are not kept apart from each other: the sandbox keeps them apart from
  the node only.
