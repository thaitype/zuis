---
title: Wire types, open values and the contract
status: active
follows: [PRN-9]
---

`zuis-api` holds the types of the HTTP API.

Status and outcome are strings on the wire. A value this build does not know decodes as
`unknown`. Answers may carry new fields. Request bodies refuse unknown fields.

An error is `{"error": {"code", "message", "retry_safe", "detail"}}`, where `detail` is left out
when there is none.

`api/openapi.json` is what `zuisd openapi` prints, and a test fails if the committed file
differs. `api/schema.d.ts` is generated from it. `api/types.d.ts` is what a TypeScript client
should use: it leaves status and outcome open. `api/types.test-d.ts` checks with `tsc` that values
from a newer server fit.

An API change regenerates these files in the same commit.
