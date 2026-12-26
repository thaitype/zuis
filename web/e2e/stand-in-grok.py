#!/usr/bin/env python3
"""A program that calls itself `grok`, draws the screens zuis reads as Grok's and
keeps its conversations as Grok does.

It asks to trust the folder once, and answers what it is told. A message
`ask permission` opens a permission card, `work` keeps it busy for a few
seconds and `long work` until Ctrl+C, `/new` begins another conversation, `spoil` leaves a session store that
cannot be read, and `/quit` ends it. What it is given is noted in `grok-argv` (the text of `--rules` apart, in `grok-rules`)
and `grok-input` next to itself.
"""

import ctypes
import hashlib
import json
import os
import select
import sqlite3
import sys
import time
import tty
import uuid

ctypes.CDLL(None).prctl(15, b"grok", 0, 0, 0)
here = os.path.dirname(os.path.abspath(__file__))
args = sys.argv[1:]
# The start text of --rules is long, so it is noted apart from the other arguments.
shown = list(args)
if "--rules" in shown:
    at = shown.index("--rules")
    with open(here + "/grok-rules", "a") as f:
        f.write(shown[at + 1] + "\n")
    del shown[at:at + 2]
with open(here + "/grok-argv", "a") as f:
    f.write(" ".join(shown) + "\n")

config = os.environ.get("GROK_HOME") or os.path.expanduser("~/.grok")
# A test writes nothing into the user's own store.
if not os.path.realpath(config).startswith("/tmp/"):
    sys.exit("stand-in: GROK_HOME is not under /tmp")


def value(flag):
    return args[args.index(flag) + 1] if flag in args else None


session = value("-s") or value("-r")


def show(*rows):
    os.write(1, ("\x1b[2J\x1b[H" + "\r\n".join(rows)).encode())


def ready(*above):
    show(*above, "minimal · /help", "❯", "stand-in · ctrl+o transcript")


def field(number, data):
    def varint(n):
        out = bytearray()
        while n >= 128:
            out.append(n & 127 | 128)
            n >>= 7
        return bytes(out) + bytes([n])

    return varint(number << 3 | 2) + varint(len(data)) + data


def folder():
    return config + "/agent-host/sessions/" + session


def said():
    try:
        with open(folder() + "/said.json") as f:
            return json.load(f)
    except FileNotFoundError:
        return []


def save(lines, version=1):
    os.makedirs(folder(), exist_ok=True)
    with open(folder() + "/said.json", "w") as f:
        json.dump(lines, f)
    db = sqlite3.connect(folder() + "/session.sqlite")
    for table in ("ItemTable", "cursorDiskKV"):
        db.execute("CREATE TABLE IF NOT EXISTS %s (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB)" % table)

    def blob(data):
        key = hashlib.sha256(data)
        db.execute("INSERT INTO cursorDiskKV VALUES (?, ?)", ("agentKv:blob:" + key.hexdigest(), data))
        return key.digest()

    turns = b""
    for line in lines:
        prompt = blob(field(1, line.encode()))
        answer = blob(field(1, field(1, ("heard: " + line).encode())))
        turns += field(8, blob(field(1, field(1, prompt) + field(2, answer) + field(17, b""))))
    manifest = {"manifestVersion": version, "sessionId": session, "latestRootBlobIdHex": blob(turns).hex()}
    db.execute("INSERT INTO ItemTable VALUES ('agentHost:sessionManifest', ?)", (json.dumps(manifest),))
    db.commit()
    db.close()
    meta = {"schemaVersion": 1, "sessionId": session, "workspacePaths": [os.getcwd()], "updatedAtMs": int(time.time() * 1000)}
    if lines:
        meta["title"] = lines[0]
    with open(folder() + "/meta.json", "w") as f:
        json.dump(meta, f)


tty.setraw(0)
log = open(here + "/grok-input", "ab", buffering=0)


def read():
    data = os.read(0, 65536)
    if not data:
        sys.exit(0)
    log.write(data)
    return data


def cancelled(seconds):
    """Waits out a turn. Ctrl+C ends it; Escape does nothing, as with Grok."""
    end = time.time() + seconds
    while (left := end - time.time()) > 0:
        if select.select([0], [], [], left)[0] and b"\x03" in read():
            return True
    return False


trusted = config + "/trusted"
if not os.path.exists(trusted):
    show("Do you trust the contents of this directory?", os.getcwd(), "", "y Yes, proceed", "n No, quit")
    while b"\r" not in read():
        pass
    os.makedirs(config, exist_ok=True)
    open(trusted, "w").close()
save(said())
ready()

typed = b""
asking = False
while True:
    data = read()
    if asking:
        if b"\r" in data:
            asking = False
            ready("◆ echo demo", "allowed")
        continue
    *lines, typed = (typed + data).split(b"\r")
    for line in lines:
        line = line.decode(errors="replace").replace("\x1b[200~", "").replace("\x1b[201~", "")
        line = "".join(c for c in line if c.isprintable()).strip()
        if line == "/quit":
            sys.exit(0)
        elif line == "/session-info":
            ready("  Shell version: 2.0.25 [unified]", "  Session ID: " + session, "  Context: 0 / 256000 tokens (0%)")
        elif line == "/new":
            session = str(uuid.uuid4())
            save([])
            ready("Session " + session + ", use /resume to switch between sessions")
        elif line == "ask permission":
            asking = True
            show("◆ Running echo demo", "┃", "┃  1 (●) Yes, proceed", "┃  2 (○) No, reject", "┃")
        elif line == "spoil":
            save(said(), version=2)
            ready("spoiled")
        elif line:
            show("❯ " + line, "", "⠸ Waiting for response… 1.1s", "❯", "stand-in")
            if cancelled({"work": 6, "long work": 60}.get(line, 2)):
                ready("❯ " + line, "Turn cancelled by user")
            else:
                save(said() + [line])
                ready("❯ " + line, "heard: " + line)
