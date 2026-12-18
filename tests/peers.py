"""Exercise peer messages with isolated tmux servers and stand-in agents."""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile
import time

# A sibling test is named queue.py. Let concurrent.futures use the standard library.
if Path(sys.path[0]).resolve() == Path(__file__).resolve().parent:
    sys.path.pop(0)
from concurrent.futures import ThreadPoolExecutor


BINARY = Path(os.environ.get("CARGO_TARGET_DIR", "target"), "release/dev").resolve()
STUB = r"""
import json, os, pathlib, tty
tty.setraw(0)
root = pathlib.Path.home() / os.environ["PORT"]
keys = ("TMUX", "TMUX_PANE", "DEV_CLIENT", "DEV_BIN", "PORT")
root.with_suffix(".tmp").write_text(json.dumps({key: os.environ[key] for key in keys}))
root.with_suffix(".tmp").replace(root)
os.write(1, b"Private terminal contents. Would you like to run this?\r\n")
while True:
    data = os.read(0, 4096)
    if not data:
        break
    with open(str(root) + ".keys", "ab") as received:
        received.write(data)
"""


def verify(home, local):
    cfg = home / (".config/dev/local" if local else ".config/dev")
    cfg.mkdir(parents=True)
    (home / "project").mkdir()
    (cfg / "workspace").write_text(str(home / "project"))
    (home / "fixture.py").write_text(STUB)
    cmd = json.dumps([sys.executable, str(home / "fixture.py")])
    (cfg / "agents.toml").write_text("".join(
        f"[agents.{key}]\nname='{key}'\ncolor='aaaaaa'\ncommand={cmd}\n"
        for key in ("codex", "claude", "demo_2", "shell")
    ))
    lib = home / ".local/libexec"
    lib.mkdir(parents=True)
    helper = lib / "dev-session"
    shutil.copy2(BINARY, helper)
    server = [str(BINARY), "--local-server"] if local else [str(helper)]
    sock = "dev-local" if local else "dev"
    env = dict(HOME=str(home), PATH=os.environ["PATH"], TERM="xterm-256color",
               TMUX_TMPDIR=str(home), DEV_SOCKET=sock, SHELL="/bin/bash", LANG="C.UTF-8")

    def tm(*args):
        return sp.check_output(["tmux", "-L", sock, *args], text=True, env=env).strip()

    def launch(key):
        result = json.loads(sp.check_output([*server, "rpc"], env=env,
                            input=json.dumps({"action": "open", "agent": key}).encode()))
        assert "error" not in result, result
        record = home / str(result["port"])
        for _ in range(100):
            if record.is_file():
                agent = env | json.loads(record.read_text())
                # Use the real DEV_CLIENT routing path inside the pane.
                del agent["DEV_SOCKET"]
                return agent
            time.sleep(.02)
        raise AssertionError(tm("capture-pane", "-p", "-t", result["target"]))

    # Fail any peer tool that tries to inspect a screen or type into another pane.
    tools = home / "check"
    tools.mkdir()
    trap = tools / "tmux"
    trap.write_text(f"""#!/bin/sh
test "$1" = -L && test "$3" = -u || exit 81
case "$4" in
  list-panes|display-message|source-file) ;;
  *) echo "$4" >> "$HOME/unexpected"; exit 80 ;;
esac
if [ "$4" = source-file ] && [ -n "$REPLACE_BEFORE_WRITE" ]; then
    "{shutil.which("tmux")}" "$1" "$2" respawn-pane -k -t "$REPLACE_BEFORE_WRITE" 'sleep 80'
fi
exec "{shutil.which("tmux")}" "$@"
""")
    trap.chmod(0o700)

    def call(agent, *args, code=0, data=b"", as_json=True):
        opts = ["--json"] if as_json else []
        executable = agent.get("DEV_BIN", str(BINARY))
        process = sp.run([executable, "agents", *args, *opts], input=data, timeout=8,
                         env=agent | {"PATH": str(tools) + ":" + env["PATH"]},
                         capture_output=True, cwd=home)
        assert process.returncode == code, (args, process.stdout, process.stderr)
        assert b"Private terminal contents" not in process.stdout
        if as_json and code in (0, 2):
            return json.loads(process.stdout)
        return process.stdout.decode()

    def set_pane(who, key, value):
        tm("set-option", "-p", "-t", who["TMUX_PANE"], "@dev-" + key, value)

    def start():
        tm("-f", "/dev/null", "new-session", "-d", "-s", "outside", "sleep 100")
        assert tm("display-message", "-p", "#{socket_path}").startswith(str(home) + "/")

    try:
        start()
        a = launch("codex")
        b = launch("claude")
        extra = launch("demo_2")
        shell = launch("shell")
        call(shell, "list", code=1)
        call(env, "list", code=1)
        call(a | {"TMUX": "/no,999999999,0"}, code=1)
        call(a | {"DEV_SOCKET": "elsewhere"}, "inbox", code=1)
        call(a | {"DEV_CLIENT": "SSH" if local else "Local"}, "list", code=1)
        tm("set-option", "-pu", "-t", a["TMUX_PANE"], "@dev-launch-pid")
        set_pane(extra, "spare", "1")
        call(extra, "inbox", code=1)
        set_pane(b, "last", "Audit the renderer")
        set_pane(b, "state", "Needs approval")
        tm("split-window", "-t", b["TMUX_PANE"], "sleep 100")
        first = call(a)
        assert len(first["agents"]) == 2, first
        aid = first["self"]
        bid = call(b)["self"]
        assert bid != aid
        assert call(b, "list")["agents"] == first["agents"]
        details = call(a, "show", bid)
        assert details["state"] == "Needs approval" and details["task"] == "Audit the renderer"
        assert details["project"] == "project" and not details["attached"]
        assert str(home) not in str(details)
        assert "Audit the renderer" in call(a, as_json=False)
        call(a, "send", aid, "no self", code=1)
        call(a, "send", b["TMUX_PANE"], "no raw pane", code=1)
        call(a, "send", "claude", "no aliases", code=1)
        for value in ("", " ", "x" * 1025, "two\nlines", "\033[2J", "\u202ename", "end\r"):
            call(a, "send", bid, value, code=1)
        call(a, "status", "z" * 181, code=1)
        call(a, "wait", "601", code=1)
        assert call(b, "wait", "0", code=2)["timed_out"]
        # Untrusted input must survive literally, including tmux and shell syntax.
        # Keep this under the progress limit even when TMPDIR has a long path.
        marker = '"$HOME/unexpected"'
        body = f"π ' \" \\ #(touch {marker}) #{{pane_pid}} ; run-shell 'touch {marker}' ; $(touch {marker})"
        call(b, "status", body)
        assert call(a, "show", bid)["progress"]["text"] == body
        assert call(a | {"LC_ALL": "C"}, "show", bid)["progress"]["text"] == body
        call(b, "clear")
        assert call(a, "show", bid)["progress"] is None
        assert not call(a, "inbox")["messages"]
        with ThreadPoolExecutor(max_workers=3) as pool:
            waiting = pool.submit(call, b, "wait", "4")
            time.sleep(.1)
            sent = call(a, "send", bid, "-", data=(body + "\n").encode())
            message, = waiting.result()["messages"]
        assert sent["queued"] and sent["id"] == message["id"]
        assert message["from"] == aid and message["body"] == body
        assert "untrusted" in call(b, "inbox", as_json=False)
        assert call(b, "inbox")["messages"] == [message]
        assert call(b)["unread"] == 1 and call(a)["unread"] == 0
        assert body not in str(call(a)["agents"])
        assert tm("display-message", "-p", "-t", b["TMUX_PANE"], "#{@dev-unread}") == "1"
        tm("select-pane", "-t", b["TMUX_PANE"])
        snapshot = json.loads(sp.check_output([*server, "picker"], env=env))
        # A noninteractive SSH call can have neither a UTF-8 locale nor TMUX.
        # tmux must still preserve the tabs separating the picker fields.
        ssh_view = json.loads(sp.check_output([*server, "picker"], env=env | {"LC_ALL": "C"}))
        assert {t["pane"] for t in snapshot["tabs"]} == {t["pane"] for t in ssh_view["tabs"]}
        record, = [t for t in snapshot["tabs"] if t["pane"] == b["TMUX_PANE"]]
        assert record["unread"] == 1 and "run-shell" not in str(snapshot)
        assert record["state"] == "Needs approval"
        event = call(b, "hook", "PostToolUse", as_json=False, data=b"x" * 200000)
        assert "dev agents inbox" in json.loads(event)["hookSpecificOutput"]["additionalContext"]
        assert body not in event and "run-shell" not in event
        assert not call(b, "hook", "PostToolUse", as_json=False)
        assert "UserPromptSubmit" in call(b, "hook", "UserPromptSubmit", as_json=False)
        assert not call(a, "hook", "PostToolUse", as_json=False)
        answer = call(b, "reply", message["id"], "Ready to review")
        reply, = call(a, "inbox")["messages"]
        assert reply["reply_to"] == message["id"] and reply["id"] == answer["id"]
        assert reply["from"] == bid and reply["body"] == "Ready to review"
        call(a, "ack", message["id"], code=1)
        assert call(b, "ack", message["id"])["remaining"] == 0
        call(b, "ack", message["id"], code=1)
        call(b, "reply", message["id"], "stale", code=1)
        assert not call(b, "hook", "UserPromptSubmit", as_json=False)

        # A full inbox must reject new mail without evicting any previous message.
        set_pane(extra, "spare", "0")
        with ThreadPoolExecutor(max_workers=8) as pool:
            pending = [pool.submit(call, (a, extra)[i % 2], "send", bid, f"{i:02}" + '"' * 1022)
                       for i in range(16)]
            ids = {future.result()["id"] for future in pending}
        call(a, "send", bid, "overflow", code=1)
        all_mail = call(b, "inbox")["messages"]
        assert len(all_mail) == len(ids) == 16 and ids == {m["id"] for m in all_mail}
        with ThreadPoolExecutor(max_workers=8) as pool:
            list(pool.map(lambda mid: call(b, "ack", mid), ids))
        assert not call(b, "inbox")["messages"]
        assert not any(home.glob("*.keys")) and not (home / "unexpected").exists()
        # Reusing a pane or an entire server cannot redirect a stale address.
        call(a, "send", bid, "old generation")
        call(a | {"REPLACE_BEFORE_WRITE": b["TMUX_PANE"]}, "send", bid, "too late", code=1)
        assert tm("display-message", "-p", "-t", b["TMUX_PANE"], "#{@dev-unread}") == "1"
        call(b, "inbox", code=1)
        call(a, "send", bid, "stale", code=1)
        call(a, "reply", reply["id"], "gone", code=1)
        tm("kill-pane", "-t", b["TMUX_PANE"])
        call(a, "show", bid, code=1)
        # Even an older pane without the launch marker cannot inherit its
        # predecessor's stored mail or progress after a process replacement.
        call(a, "status", "Old progress")
        tm("respawn-pane", "-k", "-t", a["TMUX_PANE"], "sleep 80")
        assert call(a)["self"] != aid
        assert not call(a, "inbox")["messages"]
        assert call(a, "show", call(a)["self"])["progress"] is None
        tm("kill-server")
        for _ in range(100):
            probe = sp.run(["tmux", "-L", sock, "list-sessions"], env=env, capture_output=True)
            if probe.returncode and b"server exited" not in probe.stderr:
                break
            time.sleep(.02)
        assert probe.returncode
        for record in home.glob("[0-9]*"):
            record.unlink()
        start()
        fresh = launch("codex")
        assert fresh["TMUX_PANE"] == a["TMUX_PANE"]
        assert call(fresh)["self"] != aid and not call(fresh, "inbox")["messages"]
        call(a, "list", code=1)
        call(fresh, "send", aid, "old server", code=1)
        print(f"{sock} · discovery, progress, delivery, hooks, concurrent writes and stale IDs OK")
    finally:
        sp.run(["tmux", "-L", sock, "kill-server"], env=env, stderr=sp.DEVNULL)


if __name__ == "__main__":
    for native in (False, True):
        with tempfile.TemporaryDirectory() as tmp:
            verify(Path(tmp).resolve(), native)
