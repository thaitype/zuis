# Security

## Report a problem

Report it privately, through GitHub: open the **Security** tab of this repository and choose
**Report a vulnerability**. Please do not put it in a public issue.

Say what you did, what happened, and which commit you ran. Leave tokens, passwords and other
secrets out.

## No authentication

`zuisd` has none. Whoever reaches its port drives every bot, reads its screen and can run any
command as you. It listens on loopback only unless told otherwise; do not run it on a shared
machine, and do not forward or proxy the port.

That is how it is meant to work at this stage, not a problem to report. See
[limitations](docs/limitations.md#security).
