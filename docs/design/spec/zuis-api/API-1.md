---
title: Wire types, open values and the contract
status: active
follows: [PRN-9]
---

`zuis-api` holds the types of the HTTP API.

Status and outcome are strings on the wire. A value this build does not know is kept as it came,
in `Other`, and is to be treated like `unknown`. The OpenAPI document lists only the known values.
Answers may carry new fields. Request bodies refuse unknown fields.

An error is `{"error": {"code", "message", "retry_safe", "detail"}}`, where `detail` is left out
when there is none.

`api/openapi.json` is what `zuisd openapi` prints, and a test fails if the committed file
differs. `api/schema.d.ts` is generated from it. `api/types.d.ts` is what a TypeScript client
should use: it leaves status and outcome open. `api/types.test-d.ts` checks with `tsc` that values
the schema does not list fit.

An API change regenerates these files in the same commit.
