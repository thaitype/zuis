#!/usr/bin/env python3
"""A stand-in for Claude Code in the test image: it answers in a terminal, tells the
SessionStart hook which conversation it is, saves what is said, and notes the NAMES of
its environment variables, and the length (never the value) of the credential's."""
import ctypes, json, os, re, subprocess, sys, tty, uuid

# Herdr knows an agent by the name of its process: a script shows as python3 otherwise.
ctypes.CDLL(None).prctl(15, b"claude", 0, 0, 0)
args = sys.argv[1:]
home = os.path.expanduser("~")
note = home + "/fake-agent"
os.makedirs(note, exist_ok=True)
with open(note + "/argv", "a") as f:
    f.write(" ".join(args) + "\n")
token = os.environ.get("CLAUDE_CODE_OAUTH_TOKEN", "")
with open(note + "/env", "w") as f:
    for name in sorted(os.environ):
        f.write(name + "\n")
    f.write("CLAUDE_CODE_OAUTH_TOKEN length=%d\n" % len(token))
# What a signed-in start looks like to a seeded .claude.json.
try:
    with open(home + "/.claude.json") as f:
        onboarded = bool(json.load(f).get("hasCompletedOnboarding"))
except Exception:
    onboarded = False
with open(note + "/onboarded", "w") as f:
    f.write("yes\n" if onboarded else "no\n")

def value(flag):
    return args[args.index(flag) + 1] if flag in args else None

session = value("--session-id") or value("--resume")

def tell(source):
    settings = value("--settings")
    if not settings:
        return
    for group in json.loads(settings)["hooks"]["SessionStart"]:
        for hook in group["hooks"]:
            told = json.dumps({"session_id": session, "source": source})
            subprocess.run(["sh", "-c", hook["command"]], input=told.encode(), check=True)

def append(*records):
    config = os.environ.get("CLAUDE_CONFIG_DIR") or home + "/.claude"
    there = config + "/projects/" + re.sub("[^A-Za-z0-9]", "-", os.getcwd())
    os.makedirs(there, exist_ok=True)
    with open(there + "/" + session + ".jsonl", "a") as f:
        for record in records:
            f.write(json.dumps(record) + "\n")

def said(role, text):
    content = text if role == "user" else [{"type": "text", "text": text}]
    return {"type": role, "message": {"content": content}}

tty.setraw(0)
os.write(1, b"fake-agent ready\r\n> ")
if session:
    tell("resume" if value("--resume") else "startup")
seen, typed = b"", b""
while b"/exit\r" not in seen:
    data = os.read(0, 65536)
    if not data:
        break
    seen = (seen + data)[-64:]
    os.write(1, data.replace(b"\r", b"\r\n> "))
    *lines, typed = (typed + data).split(b"\r")
    for line in lines:
        line = re.sub("\x1b\\[[0-9;]*[~A-Za-z]", "", line.decode(errors="replace")).strip()
        if line and line != "/exit" and session:
            append(said("user", line), said("assistant", "heard: " + line))
