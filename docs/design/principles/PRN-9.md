---
title: Clients accept values they do not know
status: active
---

**A client never fails to decode an answer because it holds a value or field the client does not
know.**

## Why

New agent kinds and engines add values, and a client has to keep working when they do.

## What follows

- Status, reason and outcome travel as strings. A client keeps a value it does not know and treats it
  like `unknown`.
- Unknown fields in an answer are ignored.
- The TypeScript types leave status, reason and outcome open.
- An outcome that is not `delivered` is treated as unsure.

## Where it stops

Requests are strict: the daemon refuses a field it does not know.
