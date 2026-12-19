---
title: Output for people and --json
status: active
follows: [PRN-6, PRN-9]
---

Results go to standard output. Errors, warnings and hints go to standard error.

Without `--json`, text that came from zuisd is printed without control characters, because it can
hold what an agent put on its screen. A screen keeps newlines and tabs. A single value on a line
keeps neither.

`ls` prints `NAME`, `PROFILE`, `STATUS`, `EPOCH` and `HOME`. `profiles` prints `NAME`, `KIND`,
`MODEL` and `DESCRIPTION`. A status or outcome this build does not know is printed as it came.

With `--json`, a successful answer is printed as zuisd sent it, with fields this build does not
know. `ls` over several pages prints one object with all items and `next` set to null. A refusal
prints zuisd's error body to standard error. Other failures stay plain text. `rm` and `keys`
print nothing on success.

A reader that closes the output early, as with `| head`, is not an error.
