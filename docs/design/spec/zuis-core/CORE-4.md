---
title: The send gate and text cleaning
status: active
follows: [PRN-1, PRN-2, PRN-5]
---

A send passes these steps in order. A step that fails writes nothing.

1. The bot exists (`bot_not_found`) and its lifecycle is `started` (`bot_not_started`).
2. The text is not empty (`invalid_request`) and not over the size limit (`message_too_large`).
3. The bot's lock is taken (`bot_busy`), and step 1 is checked again.
4. The text is cleaned. If nothing is left, `invalid_request`.
5. Exactly one pane has the label (`bot_missing`, `bot_ambiguous`).
6. The reason is `ready`. Otherwise `bot_not_running`, `bot_blocked`, `bot_working` or
   `bot_not_ready`.
7. The engine gets the text as one input, followed by Enter.

The size limit is 32 KiB of the text as received. It can be raised to 512 KiB, because engines
drop much larger requests without an answer.

Cleaning turns `\r\n` into `\n` and removes every other control character except `\n` and `\t`.
One of them can end a paste early or interrupt the agent. The result reports how many were
removed and how many bytes were written.

If step 7 ends in a timeout or a lost connection, the send succeeds with the outcome
`uncertain`. It is not sent again.

A send that passes step 2 is recorded in the message ledger with its outcome or its error
(`SERVER-6`).
