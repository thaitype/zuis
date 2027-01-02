#!/usr/bin/env python3
"""A program that calls itself `claude` and draws screens Herdr reads as Claude's.

It asks to trust a new home, takes pasted messages, and saves a conversation like
Claude Code does. A message `ask permission` opens a permission form, `work`
keeps it busy for a few seconds, `later` changes the screen by itself after a
while, `rows` prints more than a screen holds, `burst` saves many turns at
once and `/exit` ends it. What it is given is noted
in `argv` and `input` next to itself, each `/exit` it obeys in `exits`, and the
size of its terminal, whenever that changes, in `size`.
"""

import ctypes
import json
import os
import re
import select
import signal
import sys
import tty

ctypes.CDLL(None).prctl(15, b"claude", 0, 0, 0)
here = os.path.dirname(os.path.abspath(__file__))
args = sys.argv[1:]
with open(here + "/argv", "a") as f:
    f.write(" ".join(args) + "\n")



def note_size(*_):
    columns, lines = os.get_terminal_size(0)
    with open(here + "/size", "w") as f:
        f.write("%dx%d" % (columns, lines))


signal.signal(signal.SIGWINCH, note_size)
note_size()

RULE = "─" * 60
# The input box of Claude Code has a no-break space after its mark.
PROMPT = "❯\u00a0"
PASTE = re.compile(rb"\x1b\[20[01]~")


def draw(*lines):
    os.write(1, ("\x1b[2J\x1b[H" + "\r\n".join(lines)).encode())


def idle(*said):
    draw(*said, RULE, PROMPT, RULE, "  ? for shortcuts")


def trust(yes):
    draw(
        " Trust this folder?",
        " " + os.getcwd(),
        " Files here can run code without asking.",
        ("   " if yes else " ❯ ") + "No, exit",
        (" ❯ " if yes else "   ") + "Yes, I trust this folder",
        " enter to confirm · esc to cancel",
    )


def permission():
    draw(RULE, " Bash command", "   touch made", "", " Do you want to proceed?",
         " ❯ 1. Yes", "   2. No", "", " Esc to cancel")


def save(role, text):
    for flag in ("--session-id", "--resume"):
        if flag in args:
            config = os.environ.get("CLAUDE_CONFIG_DIR") or os.path.expanduser("~/.claude")
            there = config + "/projects/" + re.sub("[^A-Za-z0-9]", "-", os.getcwd())
            os.makedirs(there, exist_ok=True)
            content = text if role == "user" else [{"type": "text", "text": text}]
            with open(there + "/" + args[args.index(flag) + 1] + ".jsonl", "a") as f:
                f.write(json.dumps({"type": role, "message": {"content": content}}) + "\n")


def answer(text):
    save("assistant", text)
    idle("● " + text)


tty.setraw(0)
os.write(1, b"\x1b[?2004h")
trusted = os.getcwd() + "/.trusted"
state = "idle" if os.path.exists(trusted) else "trust"
yes = False
if state == "trust":
    trust(yes)
else:
    idle("stand-in ready")

pending = b""
with open(here + "/input", "ab", buffering=0) as log:
    while True:
        data = os.read(0, 65536)
        if not data:
            break
        log.write(data)
        if state == "trust":
            if b"\x1b[B" in data or b"\x1b[A" in data:
                yes = b"\x1b[B" in data
                trust(yes)
            elif b"\r" in data:
                if not yes:
                    break
                open(trusted, "w").close()
                state = "idle"
                idle("stand-in ready")
            continue
        if state == "permission":
            if b"\r" in data:
                state = "idle"
                answer("made")
            continue
        # A key pressed on its own is no part of a message.
        if data.startswith(b"\x1b") and not data.startswith(b"\x1b[20"):
            continue
        pending += data
        # Enter submits, unless it is part of a paste.
        if not pending.endswith(b"\r") or pending.count(b"\x1b[200~") > pending.count(b"\x1b[201~"):
            continue
        message = PASTE.sub(b"", pending[:-1]).decode(errors="replace")
        while "\x7f" in message:
            before, after = message.split("\x7f", 1)
            message = before[:-1] + after
        pending = b""
        if message == "/exit":
            with open(here + "/exits", "a") as f:
                f.write("exit\n")
            break
        save("user", message)
        if message == "ask permission":
            state = "permission"
            permission()
        elif message == "work":
            draw("❯ work", "", "✳ Working… (3s · esc to interrupt)", RULE, PROMPT, RULE, "  esc to interrupt")
            # Escape ends the work early. It is read here: left unread, it
            # would be taken as the start of the next message.
            if select.select([0], [], [], 8)[0]:
                log.write(os.read(0, 65536))
            answer("done")
        elif message == "hold":
            # Works until it is stopped with Escape, so that what is sent waits as long as it takes.
            # What is typed into the turn is taken, and the turn goes on.
            working = ("❯ hold", "", "✳ Working… (3s · esc to interrupt)", RULE, PROMPT, RULE, "  esc to interrupt")
            draw(*working)
            steered = b""
            while select.select([0], [], [], 120)[0]:
                data = os.read(0, 65536)
                log.write(data)
                if not data or (data.startswith(b"\x1b") and not data.startswith(b"\x1b[20")):
                    break
                steered += data
                if steered.endswith(b"\r") and steered.count(b"\x1b[200~") <= steered.count(b"\x1b[201~"):
                    save("user", PASTE.sub(b"", steered[:-1]).decode(errors="replace"))
                    steered = b""
                    draw(*working)
            answer("held")
        elif message == "later":
            idle("● waiting")
            select.select([], [], [], 6)
            answer("done later")
        elif message == "burst":
            for i in range(1, 93):
                save("user", "old question %d." % i)
                save("assistant", "old reply %d." % i)
            answer("burst over")
        elif message == "rows":
            os.write(1, "".join("row %d\r\n" % i for i in range(1, 601)).encode())
            os.write(1, "\r\n".join((RULE, PROMPT, RULE, "  ? for shortcuts")).encode())
        else:
            answer("got: " + message.split("\r")[0].split("\n")[0][:60])
