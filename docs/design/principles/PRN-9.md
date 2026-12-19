---
title: Clients accept values they do not know
status: active
---

**A client never fails to decode an answer because a newer server sent a new value or field.**

## Why

The daemon and its clients are updated at different times.

## What follows

- Status and outcome travel as strings. A value a client does not know is treated as `unknown`.
- Unknown fields in an answer are ignored.
- The TypeScript types leave status and outcome open.
- An outcome that is not `delivered` is treated as unsure.

## Where it stops

Requests are strict: the daemon refuses a field it does not know.
