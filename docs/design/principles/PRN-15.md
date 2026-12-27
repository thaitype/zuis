---
title: zuis claims a security boundary only with a test that proves it
status: active
---

**zuis says that something is kept apart only where a test proves it. Every security boundary,
each of its guarantees and the test that proves each one are listed in one catalog, and what does
not hold is said too.**

## Why

A boundary that nobody tests is a claim. It holds on the day it is written, and the code moves on
without it. A user who reads that a bot is sandboxed decides what to trust by it, so the claim must
stay true, and what it does not cover must be just as plain.

## What follows

- The catalog `docs/design/catalog/security-boundaries.md` lists each boundary, each guarantee and
  the tests that prove it. A test is named as `<path>::<function>`, with `"needs": "docker"` when
  it proves the guarantee only in a run with Docker, so that a run without Docker is not taken as
  proof. A guarantee with no test has `not_tested`, saying why.
- A test reads the catalog and fails when a test it names does not exist. It never reads this
  principle or a spec: the prose explains, the catalog is what the check rests on.
- A change that adds or moves a guarantee changes the catalog in the same change. A test that is
  renamed is renamed there too.
- What a boundary does not hold is in the catalog's `limits` and in `docs/limitations.md`.
- The rules of each boundary are written in its crate's spec (`DOCKER-2`, `DOCKER-3`, `RUNNER-1`,
  `SERVER-5`, `SERVER-7`, `SERVER-8`, `CORE-4`, `CORE-12`), which the catalog names. They are not
  written again here.

## Where it stops

- The kernel and Docker itself: zuis tests what it asks of them, not that they keep it.
- The Local runtime is no boundary (`CORE-12`). The catalog says what it does not hold, and
  nothing more is claimed.
- A test proves what it checks, not that there is no other way through. The catalog is not a proof
  that a bot cannot get out.
