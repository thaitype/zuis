# Bots: states, start, stop, keys and questions

## What a bot is

(In a Docker bot only `zuis send` and `zuis interrupt` work: the other commands below are for a `local` bot or a person's
shell. See section 1 of SKILL.md.)

A record in `zuisd` (name, profile, home folder), and, while it runs, an agent in a pane. The home
is a git repository that `zuisd` made for the bot, with the instruction file of its agent
(`CLAUDE.md` or `AGENTS.md`) and a `.gitignore`. `zuisd` makes no commit and never deletes a home:
`zuis rm` keeps it.

## States

`zuis ls` shows `STATUS` and `REASON`.

| Status | Meaning | What you can do |
| --- | --- | --- |
| `created` | never started | the person starts it |
| `idle` (`ready`) | the agent waits for a message | `zuis send` |
| `working` | it is in a turn | nothing; `zuis send` says `queued` and the message waits |
| `blocked` | it waits at a question | the person answers; `zuis peek` shows the question |
| `unknown` | zuis cannot tell what the screen says | `zuis peek`; a message sent to it waits (`queued`) |
| `stopped` | no agent runs (reason `not_running` when the agent exited by itself) | the person decides to start it |
| `stopped`, reason `gone` | a Docker bot whose container or volume was removed outside zuis | `zuis start` is `runtime_gone`; tell the person; `zuis rm NAME` clears it |

Each start raises the bot's **epoch** (1, 2, …). `zuis keys --epoch N` refuses keys meant for an
earlier start.

## Start, continue, session

- `zuis start NAME` begins a new conversation. In a new home the agent asks whether to trust the
  folder first (the bot is then `blocked`).
- `zuis start NAME --continue` resumes the conversation of the last start. A bot that was started
  and never got a message has nothing to continue: `no_session`; start it without `--continue`.
- `zuis start NAME --session ID` resumes one conversation of the bot's home by its UUID
  (`session_not_found` if it is not there, `invalid_request` if it is not a UUID).
- `zuis start NAME "text"` sends the text once the agent is ready. A start on a running bot is
  `bot_running`.
- A start can end `blocked` when the agent asks something at the start. It is not an error.

## Stop and remove

`zuis stop` asks the agent to leave and ends its pane; the conversation stays and can be continued.
`zuis rm` forgets the record, not the home; `zuis rm --force` stops a running bot first. For a bot
of the `docker` runtime the container is removed and its volume (the home) stays; the answer names
it. Neither is done to a bot the person did not name.

## Runtimes

A bot runs `local` (on this machine, as the user of `zuisd`, not sandboxed) or in `docker` (a
container of its own with a volume as its home, sandboxed). `zuis create --runtime` chooses; make
Docker bots when the person did not say otherwise and Docker is available (`runtime_unavailable`
says it is not). See section 5a of SKILL.md.

## Keys and the questions a bot waits at

`zuis peek NAME` shows the question. The usual ones:

- **Trust this folder?** For the first start in a home. The first choice is "No, exit": `Enter` on
  it ends the agent. "Yes" is the second: `Down`, `Enter`.
- **A permission card** ("Do you want to proceed?") before a command the agent wants to run, in the
  permission mode `manual`. A bot that runs `zuis send` meets it too, once, unless the person lets
  the command through for good in the card, or chooses a looser permission mode (section 6 of SKILL.md).

Do not answer these for another bot, and do not answer your own: tell the person. The choice
decides what the agent may run, and what a folder may run on their machine.

`zuis keys NAME Down Enter` presses two keys. `zuis keys NAME y` types one character. Keys are
typed only if the agent's program is in front in the pane (`bot_not_running` otherwise).
`Ctrl+Z` is refused for Claude Code. Pressing `Escape` ends a turn of Claude Code; Grok ends one with
`C-c`.

## Two kinds

| Kind | Agent | Conversations |
| --- | --- | --- |
| `claude-code` | Claude Code | kept by it; zuis follows `/clear` and compaction |
| `grok` | Grok, in its minimal mode | kept by it |

The screen of a Grok bot is read to know its state, so one outside its minimal mode shows `unknown`.
