---
title: Every call to zuisd is authenticated
status: draft
---

**zuisd serves no call that has not proved itself, unless the user turns auth off on a loopback
address.**

## Why

Anyone who can reach the address can drive every bot. A process on the same machine is no
exception: being local proves nothing about who is calling.

## What follows

- Every route needs a credential, except the few that hold no data and the ones that hand out
  credentials (`SERVER-1`). A call without one gets 401.
- Every authenticated caller has the same full rights. There are no roles and no scopes.
- The command line proves itself like any other program: it is a client with a secret, and it
  gets a token (`CLI-3`).
- Every way to authenticate that is turned on is accepted side by side. When one way fails, zuis
  never switches to another by itself.
- `ZUIS_AUTH=false` turns auth off. zuisd accepts it only when it listens on a loopback address,
  refuses to start otherwise, and warns at every start while auth is off.
- zuisd does not hand its secrets to bots: they are not in a bot's environment, and their paths
  are not told to a bot (`SERVER-5`, `HERDR-3`, `SERVER-4`).

## Where it stops

- zuis does no TLS. From anywhere but this machine, zuisd sits behind an HTTPS proxy.
- Bots run as the same OS user as zuisd. A bot that goes looking can read the client file, the
  signing key and `zuis.db`, and so act on the API. Running bots as another OS user is the fix,
  and zuis does not do it.
- Auth tells callers from non-callers, not people from each other.
