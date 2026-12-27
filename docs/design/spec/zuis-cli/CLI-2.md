---
title: Output for people and --json
status: active
follows: [PRN-6, PRN-9]
---

Results go to standard output. Errors, warnings and hints go to standard error.

Without `--json`, text that came from zuisd is printed without control characters, because it can
hold what an agent put on its screen. A screen keeps newlines and tabs. A single value on a line
keeps neither.

`ls` prints `NAME`, `STATUS`, `REASON`, `PROFILE`, `KIND`, `RUNTIME`, `SANDBOX` (`yes` or `no`),
`USER` and `HOME`. `USER` is the uid the agent runs as, followed by `(you)` when that is the user of
zuisd, as in `1000 (you)`, and `-` while it is not known (`CORE-12`). `profiles` prints `NAME`, `KIND`,
`SOURCE`, `MODEL` and `DESCRIPTION`. `client ls` prints `NAME`, `STATE` (`enabled` or `disabled`),
`GENERATION` and `CREATED`, by name. A status, reason or outcome this build does not know is printed as it came.

`ls` sorts by status, in the order of `CORE-3`, then by name. A status this build does not know
sorts with `unknown`. `REASON` is `-` when it is the same word as the status. `start` and `stop`
print the status, and the reason in brackets when it says more. `start` with a message then
prints what became of it, as `send` does.

With `--json`, a successful answer is printed as zuisd sent it, with fields this build does not
know. It has both `status` and `reason`, and `ls` keeps the order of the server, which is by name. `ls` over several pages prints one object with all items and `next` set to null. A refusal
prints zuisd's error body to standard error. Other failures stay plain text. `keys`
prints nothing on success. `rm` prints nothing when it left nothing; when it left something, such as
a kept volume, it prints zuisd's answer as it was sent, `{"detail": ..., "volume": {"name": ...,
"kept": ...}}`. Without `--json`, `rm` prints `removed <name>; its home is kept`, then the detail
when there is one. `client add` prints `made client <name>` and `client rotate` prints
`new secret for client <name>`, then `secret: <secret>`; both say on standard error that the secret
is shown once. `auth setup-code` prints `setup code: <code>`, and says on standard error how long it works. `auth log`
prints `AT`, `VIA`, `ACTOR`, `ACTION`, `TARGET`, `SIZE` and `OUTCOME`, with `-` for what a row has not.
`auth password` and `auth sign-out-all` print one line. `logs` prints `ID`, `AT`, `FROM`
(`bot:<name>` when `from_bot` is set, else `via/actor`, or `via` alone), `BOT`, `STATE` and `TEXT`, with `-` for what a row has not;
`TEXT` is one line, without control characters, and each newline is shown as `⏎`. With `--json` it
prints one entry per line, also with `--follow`. When the send log was reset (`logs_reset`), it
starts again from the newest page. `auth status` prints `auth: on` with `ways:`, `token url:` and `client:` (the client
and where its secret comes from), or `auth: off`.

A reader that closes the output early, as with `| head`, is not an error.
