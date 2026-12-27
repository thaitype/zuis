---
title: Sessions and attempts
status: active
follows: [PRN-11]
---

## Sessions

The cookie is `__Host-zuis_session`: `HttpOnly`, `Secure`, `SameSite=Lax`, `Path=/`, with
`Max-Age` set to the absolute lifetime. Its value is 32 random bytes, and zuisd stores only their
sha256. With `ZUIS_AUTH_ALLOW_INSECURE_HTTP=true` the cookie is `zuis_session` without `Secure`.

A session ends 12 hours after its last use, and 7 days after it began. Sessions are in `zuis.db`
and outlive a restart. Every login makes a new session. `POST /v1/auth/logout` ends one,
`POST /v1/auth/sign-out-all` ends all, and a password change ends all but the one that made it.

A session is the row in `web_sessions`: `via` is `web-password` and there is no actor, since
the password has no user name, or `web-oidc` and the IdP's `sub` is the actor. A session of a way
that is off (the local ways with `ZUIS_AUTH_LOCAL=false`, or OIDC after it is turned off) is not
accepted, and ending a session of `web-oidc` does not end the IdP's own session. A request that has an `Authorization` header is judged by it alone,
also when it sends the cookie too. The last use of a session is written at most once a minute.

**CSRF.** `GET /v1/auth/session` gives the session's CSRF value. A `POST`, `PUT` or `DELETE`
made with the cookie needs it in `X-Zuis-CSRF`, and an `Origin` of zuisd's own (the host of the
request, or `ZUIS_PUBLIC_URL`); otherwise it gets 403 `csrf_failed`. A bearer request needs
neither. The setup and the login refuse an `Origin` that is not zuisd's own the same way.

**The WebSocket.** The events socket takes the session cookie, with an `Origin` of zuisd's own
that it must send, or a bearer token in `Authorization`, which needs no `Origin`. A token is never
taken from the URL. zuisd looks again at the credential of an open socket at each look, and closes
it when the session or token ends. A socket does not count as use of the session: the page reads
what changed over HTTP, which keeps the session alive.

**Attempts.** Each failed password or client secret makes the next try of the same wait longer,
from 1 second doubling to 60 seconds. This wait is always on. By default there is no other limit;
`[auth] tries_per_minute = N` in `config.toml` (`SERVER-9`) adds one: at most N tries a minute in
all, N a whole number of 1 or more. The password counts as one name for this: a try of
`POST /v1/auth/login` or `/v1/auth/password` is a try, whoever sends it, and the answer in the wait
is 429 with `Retry-After`. Answers in that time are 429 `too_many_attempts`. Addresses are not used:
behind a proxy they are all the proxy's.

Two rules keep the wait from being got around when there is no cap:

- *One check of the password at a time.* A try of the password holds a lock from the moment it is
  taken until its outcome is written (`failed` or `succeeded`), so tries that arrive together do not
  all pass before the first one fails. The time of a try is read before it queues; a try that waited
  for a failure is therefore not later than the wait that failure began, and is refused with 429
  without a check. At most 4 tries wait; a fifth is refused at once with 429. This also bounds the
  memory the checks use, a burst being one check at a time.
- *Made-up names push out no other.* Client ids are chosen by the caller, so the failures are kept
  in three places: the password's own, the clients that exist, and names no client has. Each is
  bounded (4096 names; a name that has not failed for 10 minutes goes first, then the one that
  failed longest ago), and a name made up pushes out only another made-up name. A burst of ids
  that nobody has leaves the wait of the password and of every client as it was. Whether a client
  exists is looked up only when its secret was refused.

Client secrets are not checked one at a time: a secret is 256 random bits, so the number of guesses
that are possible in parallel is no danger; each is a hash compared in the database and costs
no memory worth bounding.
