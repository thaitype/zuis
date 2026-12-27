---
title: Error codes and retry safety
status: active
follows: [PRN-5]
---

A `CoreError` has a stable `code`, a message, an optional `detail` and `retry_safe`. Callers
match on the code, not on the message.

`retry_safe` says that sending the same request again does no harm. It does not say that it will
succeed.

| Code | `retry_safe` |
| --- | --- |
| `bot_not_found`, `profile_not_found`, `bot_not_started`, `bot_missing`, `bot_not_running`, `bot_blocked`, `bot_not_ready`, `bot_working`, `bot_busy`, `engine_failed`, `engine_unavailable`, `transcript_unreadable`, `too_many_attempts`, `idp_unavailable` | true |
| `invalid_request`, `invalid_key`, `key_not_allowed`, `bot_exists`, `home_not_empty`, `bot_running`, `bot_ambiguous`, `stale_epoch`, `stale_rev`, `message_too_large`, `profile_unknown`, `profile_unknown_kind`, `profile_exists`, `profile_read_only`, `profile_in_use`, `unsupported`, `no_session`, `session_not_found`, `start_failed`, `continue_failed`, `start_timeout`, `internal`, `unauthenticated`, `setup_needed`, `invalid_client`, `csrf_failed`, `setup_done`, `setup_code_invalid`, `home_not_allowed`, `client_exists`, `client_not_found`, `client_in_use`, `oidc_failed`, `logs_reset` | false |

One case overrides the table: keys that may have arrived are `engine_failed` with `retry_safe`
false.

The HTTP status of each code is in `SERVER-1`. The auth codes are in `SERVER-5`, `SERVER-7` (OIDC)
and `SERVER-8` (sessions and tries).
