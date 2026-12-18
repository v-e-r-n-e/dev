"""Verify report navigation never exposes the parent shell, with and without tmux."""
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time


def verify(home, embedded):
    binary = Path(os.environ.get("CARGO_TARGET_DIR", "target"), "release/dev").resolve()
    def write(name, data):
        path = home / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(data)
        return path

    write(".config/dev/host", "test.invalid")
    write(".local/share/dev/last_report.json", "{}")
    question = {"id":"q1","from":"Canvas","topic":"export","question":"Which **format**?", "status":"open", "options":["PNG","SVG"]}
    write("question",json.dumps(question)+"\n")
    write("open",json.dumps([question])+"\n")
    write("history",json.dumps([dict(question,id="q2",status="answered",answer="Vector")])+"\n")
    write(".local/libexec/dev-q", """#!/bin/sh
case "$1 $2" in
  "list --open") cat "$HOME/open" ;;
  "list --all") cat "$HOME/history" ;;
  "get q1") cat "$HOME/question" ;;
  *) exit 1 ;;
esac
""").chmod(0o700)
    write("snapshot", json.dumps({"tabs":[{"target":"$0:@0","port":12500,"task":"Publish artwork",
         "agent":"shell","program":"Shell","state":"Needs approval","attention":True}]}) + "\n")
    write("ssh", """#!/bin/sh
cat "$HOME/snapshot"
while read -r request; do
    case "$request" in
        refresh) cat "$HOME/snapshot" ;;
        *) echo '[null,null,null]' ;;
    esac
done
""").chmod(0o700)
    env = dict(os.environ, HOME=str(home), SHELL="/bin/sh", TERM="xterm-256color",
               DEV_NO_FEED="1", DEV_REDUCE_MOTION="1", PATH=str(home)+":"+os.environ["PATH"])
    for key in ("TMUX", "TMUX_PANE", "DEV_HOST", "DEV_EXPECTED_HOST", "DEV_REPORT_ORIGIN"):
        env.pop(key, None)

    def tm(*args):
        return sp.check_output(["tmux", "-S", str(home / "sock"), *args], env=env, text=True)

    def wait(label):
        for _ in range(100):
            screen = tm("capture-pane", "-p")
            if label in screen:
                return screen
            time.sleep(.03)
        raise AssertionError((label, screen))

    try:
        cmd = [str(binary), "--remote"]
        if embedded:
            cmd = ["env", "-u", "TMUX", "-u", "TMUX_PANE", *cmd]
        tm("-f", "/dev/null", "new-session", "-d", "-x", "130", "-y", "32", *cmd)
        wait("New session")
        picker = tm("display-message", "-p", "#{pane_id}").strip()
        trace = home / "trace"
        tm("pipe-pane", "-t", picker, 'cat > "$HOME/trace"')
        def click(name):
            screen=wait(name)
            for y,row in enumerate(screen.splitlines(),1):
                if name in row:
                    x=row.index(name)+2
                    tm("send-keys","-l",f"\033[<0;{x};{y}M\033[<0;{x};{y}m")
                    return
        for _ in range(2):
            click("Drawdown")
            wait("Accounts ready")
            tm("send-keys","C-k")
            wait("New session")
            assert "Questions" not in wait("Inbox  2")
            click("Inbox")
            view=wait("Which format?")
            assert "Publish artwork" in view and "Needs approval" in view
            assert "New session" not in view
            tm("send-keys","c","a","n","v","a","s")
            assert "Publish artwork" not in wait("canvas")
            tm("send-keys","C-x","Enter")
            wait("Reply or add a note")
            assert "PNG" in wait("← Inbox")
            tm("send-keys","Escape")
            wait("canvas")
            tm("send-keys","Escape")
            wait("Publish artwork")
            click("History")
            assert "Reply or add a note" not in wait("Vector")
            tm("send-keys","C-k")
            wait("New session")
            assert tm("display-message","-p","#{pane_id}").strip()==picker
        tm("new-window","-e","DEV_INBOX_WINDOW=1",str(binary),"questions","q1")
        wait("Which format?")
        wait("Reply or add a note")
        markers=home/".local/state/dev/viewing"
        assert [p.read_text() for p in markers.iterdir()]==["q1"]
        tm("send-keys","C-o")
        wait("All sessions")
        assert not list(markers.iterdir())
        tm("send-keys","Escape")
        wait("New session")
        assert sp.run([binary,"questions","../bad"],env=env,capture_output=True).returncode!=0
        write("open","[]\n")
        tm("send-keys","C-o")
        wait("Publish artwork")
        for _ in range(100):
            if "Which format?" not in tm("capture-pane","-p"):
                break
            time.sleep(.06)
        else:
            raise AssertionError("Resolved question remained in Inbox")
        tm("send-keys","C-o")
        wait("Inbox  1")
        assert len(tm("list-windows").splitlines()) == (1 if embedded else 2)
        tm("pipe-pane", "-t", picker)
        time.sleep(.05)
        raw = trace.read_bytes()
        exits = raw.count(b"\033[?1049l")
        enters = raw.count(b"\033[?1049h")
        print("embedded" if embedded else "tmux", "screen exits / entries:", exits, enters)
        assert (exits, enters) == (0, 0)
        if embedded:
            assert raw.count(b"\033[?2026h") == raw.count(b"\033[?2026l") >= 8
    finally:
        tm("kill-server")


if __name__ == "__main__":
    for embedded in [True, False]:
        with tempfile.TemporaryDirectory() as tmp:
            verify(Path(tmp).resolve(), embedded)
