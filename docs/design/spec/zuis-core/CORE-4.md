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
7. The engine gets the text as one input, followed by Enter. A send with `from_bot` is tagged
   first (below).

The size limit is 32 KiB of the text as received. It can be raised to 512 KiB, because engines
drop much larger requests without an answer.

Cleaning turns `\r\n` into `\n` and removes every other control character except `\n` and `\t`.
One of them can end a paste early or interrupt the agent. The result reports how many were
removed and how many bytes were written.

## The sender tag

When the send has `from_bot` (`SERVER-6`), zuisd types `<sender>NAME</sender>`, a newline, then
the text, where `NAME` is the `from_bot`. A send without it, from a person or a program, gets no
tag. The tag is added after the gate and after cleaning, and it does not count toward the size
limit.

In the text of every send, tagged or not, every `<sender>` and `</sender>`, with ASCII letters in
either case, has its `<` replaced by `&lt;`, so that `<sender>` becomes `&lt;sender>`. Nothing else
is changed, and no text can hold a tag that passes for the real one. The escape does not count toward the
size limit either.

The send log keeps the cleaned text, without the tag and without the escape.

If step 7 ends in a timeout or a lost connection, the send succeeds with the outcome
`uncertain`. It is not sent again.

A send that passes step 2 is recorded in the send log with its outcome or its error
(`SERVER-6`).

## In the chat view of the web page

The transcript of a bot holds the tag in the text of the turn. The web page shows a human turn as a
message from a bot when its text is exactly `<sender>NAME</sender>`, a newline and the rest, with
`NAME` by the rule of `CORE-2` (`web/src/lib/botMessage.ts`). The first line is not shown; the rest is
Markdown, as it is for a person. A tag typed by a person was escaped, so it does not match, is
shown as the text it is, and stays a message from a person. The page never unescapes it.

A message from a bot is a bubble on the right, as a person's is, in the colour of the accent, with a
header of the mark of the bot and its name, which links to the bot's page. Messages from the same bot
with no other item between them are one run: one header, and a gap of 3px. A change of bot starts a
new run. A name that is not in the bot list is shown without a link, with a dashed mark and
`· removed`. A name too long for the bubble is cut with an ellipsis and has the whole name in its
`title`. The bubble is a group with the label `Message from bot NAME`. The send log page keeps its own
look and uses the same mark.
