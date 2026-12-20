---
title: Commands and the two layers
status: active
follows: [PRN-6, PRN-7]
---

`Core::execute` takes a `Command` and returns a `CommandOutput` or a `CoreError`. The commands
create, start, stop, remove, get and list bots, send a message, send keys, peek at a screen and
list, create and remove profiles.

The core has two layers.

| Layer | Knows | Does |
| --- | --- | --- |
| Shared (`Core`) | bots, profiles, locks, limits, epochs | checks the request, picks the provider |
| Provider (`AgentProvider`) | where an agent runs | start, stop, send, reason, peek |

A provider is picked by the provider of the bot's binding. A provider with key control also offers
`TerminalControl`; without it, a key request fails with `unsupported`.

`TerminalAgent` is the one provider today. It is the only caller of `TerminalEngine`.

The core gets its storage from outside: `BotRegistry` keeps the records and `HomeMaker` makes
homes. A failed `save` or `remove` must change nothing.

One lock per bot lets one operation run at a time on a bot, while different bots run side by
side. Create, start, stop, remove, send and keys take it and give up after 5 seconds with
`bot_busy`. Get, list and peek do not take it.
