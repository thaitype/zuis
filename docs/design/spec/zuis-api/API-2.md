---
title: 'Client calls and errors: not sent or maybe sent'
status: active
follows: [PRN-5, PRN-9]
---

`Client` speaks to one zuisd over `http`. It ignores proxy settings from the environment and
waits up to 90 seconds, which is longer than a start or a stop.

A request that has an answer is a `Call`. Awaiting it gives the value. `body` gives the answer as
zuisd wrote it, with whatever this build does not know. `remove` and `keys` have no answer.

| `ClientError` | Meaning | Was the request carried out? |
| --- | --- | --- |
| `Url` | the address is not `http://host:port` | no |
| `Name` | the bot name is `.` or `..`, which would change the route | no |
| `Unreachable` | no connection | no |
| `Lost` | no usable answer | maybe |
| `Api` | zuisd refused; holds the status, the error and the body as sent | see the error code |

Each part of a path is escaped, so a name cannot change the route. The client does not retry.
