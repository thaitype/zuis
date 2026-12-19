---
title: Keys and the epoch check
status: active
follows: [PRN-2, PRN-3, PRN-5]
---

Key names are `Enter`, `Escape`, `Tab`, `BackTab` (Shift+Tab), `Up`, `Down`, `Left`, `Right`,
`Backspace`, `C-c`, `C-d` and any one printable character. Anything else is `invalid_key`.

A request holds 1 to 64 keys.

The request may carry an epoch. If it differs from the epoch of the record, the keys are refused
with `stale_epoch`, so keys meant for an earlier start do not reach a later one. Without an
epoch, the current one is used.

Keys are typed only if exactly one pane has the label and the expected process is in the
foreground. The readiness hint is not checked.

If the engine does not answer, or the connection breaks after the request was written, the error
is `engine_failed` with `retry_safe` set to false.
