---
title: zuis claims a security boundary only with a test that proves it
status: active
---

**zuis says that something is kept apart only where a test proves it. Every security boundary and
each of its guarantees are listed in one catalog, each test that proves one names it, and what does
not hold is said too.**

## Why

A boundary that nobody tests is a claim. It holds on the day it is written, and the code moves on
without it. A user who reads that a bot is sandboxed decides what to trust by it, so the claim must
stay true, and what it does not cover must be just as plain.

## What follows

- The catalog `docs/design/catalog/security-boundaries.md` lists each boundary and each guarantee,
  by its id and its claim. It names no test: a guarantee that nothing proves has `not_tested`,
  saying why.
- A test that proves a guarantee has a line above it, `// @proves <id>`, one id a line, with
  ` (docker)` after the id when it proves it only in a run with Docker, so that a run without
  Docker is not taken as proof.
- A coverage test reads the ids of the catalog and scans the tests for these lines. It fails when a
  guarantee has neither a marker nor `not_tested`, or both; when a marker names an id the catalog
  does not have; when a marker is not on a test that runs; and when a marker cannot be read. It
  prints the guarantees that are `not_tested` and those that only Docker proves. It never reads
  this principle or a spec: the prose explains, the catalog and the markers are what the check
  rests on.
- A guarantee with several tests can lose one, and the check still passes: only the loss of the
  last one fails it. So a change that takes a marker away needs a look in review.
- A change that adds or moves a guarantee changes the catalog in the same change.
- What a boundary does not hold is in the catalog's `limits` and in `docs/limitations.md`.
- The rules of each boundary are written in its crate's spec (`DOCKER-2`, `DOCKER-3`, `RUNNER-1`,
  `SERVER-5`, `SERVER-7`, `SERVER-8`, `CORE-4`, `CORE-12`), which the catalog names. They are
  not written again here.

## Where it stops

- The kernel and Docker itself: zuis tests what it asks of them, not that they keep it.
- The Local runtime is no boundary (`CORE-12`). The catalog says what it does not hold, and
  nothing more is claimed.
- A test proves what it checks, not that there is no other way through. The catalog is not a proof
  that a bot cannot get out.
