"""Exercise onboarding through real terminal input with no live provider or SSH."""
from pathlib import Path
import os
import shlex
import shutil
import subprocess as sp
import tempfile
import time


def check(home):
    binary = Path(os.environ.get("TEST_DEV", Path(os.environ.get("CARGO_TARGET_DIR", "target"), "release/dev"))).resolve()
    # Only a shell, tmux, and a fake ssh are discoverable here.
    tools = home / "bin"
    tools.mkdir()
    for name in ("tmux", "bash", "sleep", "hostname"):
        (tools / name).symlink_to(shutil.which(name))
    ssh = tools / "ssh"
    ssh.write_text("""#!/bin/sh
echo attempt >> "$HOME/probes"
case "$*" in
    *slow*) exec sleep 10 ;;
    *sample-box*) echo '{"tabs":[],"agents":[]}'; exit 0 ;;
    *) echo 'Permission denied (publickey)' >&2; exit 255 ;;
esac
""")
    ssh.chmod(0o700)
    env = dict(HOME=str(home), TMUX_TMPDIR=str(home), PATH=str(tools),
               TERM="xterm-256color", SHELL="/bin/bash", LANG=os.environ.get("LANG", "C.UTF-8"),
               DEV_REDUCE_MOTION="1", DEV_NO_FEED="1")

    def tm(*args, server="tour"):
        return sp.check_output(["tmux", "-L", server, *args], text=True, env=env, stderr=sp.DEVNULL)

    def start(args):
        tm("-f", "/dev/null", "new-session", "-d", "-x", "108", "-y", "28", "-c", str(home),
           shlex.quote(str(binary)) + " " + args + "; echo exited; sleep 60")

    def screen():
        return tm("capture-pane", "-p")

    def expect(*items):
        for _ in range(80):
            view = screen()
            if all(i in view for i in items):
                return view
            time.sleep(.04)
        raise AssertionError((items, view))

    def keys(*seq):
        tm("send-keys", *seq)
        time.sleep(.10)

    def stop():
        tm("kill-server")
        time.sleep(.12)

    def new_row():
        return next(row for row in screen().splitlines() if "New session" in row)

    cfg = home / ".config/dev"
    try:
        start("--tour")
        expect("Welcome to Dev", "TOUR")
        keys("Enter", "Down", "Enter")
        expect("Starting folder", "~/Projects/orbit")
        keys("M-BSpace")
        expect("~/Projects/▏")
        keys("C-w")
        expect("~/▏")
        keys("C-u", "~", "Enter")
        expect("Your workspace")
        keys("Down", "Down", "Right")
        expect("Claude Code")
        keys("Down", "Enter")
        expect("Prelaunch Claude Code")
        keys("Home", "Enter")
        view = expect("New session", "laptop", "workbox")
        assert "laptop" in new_row() and "Claude Code" in new_row()
        keys("Right")
        assert "workbox" in new_row()
        keys("Enter")
        expect("Practice launch", "Codex on workbox")
        keys("Escape")
        view = expect("New session")
        row = new_row()
        x, y = row.index("workbox")+1, view.splitlines().index(row)+1
        tm("send-keys", "-l", f"\033[<0;{x};{y}M\033[<0;{x};{y}m")
        time.sleep(.18)
        assert "laptop" in new_row() and "Claude Code" in new_row()
        keys("C-r", "o", "r", "b", "Space", "t", "e", "s", "t", "C-w")
        expect("›  orb")
        keys("C-u")
        expect("New session")
        tm("resize-window", "-x", "45", "-y", "14")
        expect("New Claude", "laptop")
        keys("Left", "Enter")
        expect("Practice launch", "workbox")
        stop()
        start("--tour")
        expect("Welcome to Dev")
        keys("Down", "Enter", "Enter")
        expect("New session")
        assert "workbox" in new_row()
        stop()
        assert not cfg.exists() and not (home / "probes").exists()
        start("--setup")
        expect("Welcome to Dev")
        keys("Down", "Enter", "Enter")
        expect("SSH destination")
        keys("bad-host", "Enter", "Enter")
        expect("SSH sign-in failed")
        assert not (cfg / "host").exists()
        keys("Down", "Enter", "C-u", "slow", "Enter", "Enter")
        expect("Checking SSH")
        keys("Escape")
        expect("Check & connect")
        assert not (cfg / "host").exists()
        stop()
        start("")
        expect("Welcome to Dev")
        keys("Enter")
        expect("Your workspace", "Shell")
        keys("Down", "Enter", "C-u", "/nonexistent-dev-test", "Enter")
        expect("Folder not found")
        assert not (cfg / "local/workspace").exists()
        keys("Home", "Enter")
        expect("New session", "Shell")
        assert (cfg / "local/workspace").read_text() == "~"
        assert (home / ".local/state/dev/local/agent").read_text() == "shell"
        stop()
        start("--setup")
        expect("Welcome to Dev")
        keys("Down", "Enter", "Enter")
        expect("SSH destination")
        keys("sample-box", "Enter", "Enter")
        for _ in range(50):
            if (cfg / "default").exists():
                break
            time.sleep(.05)
        assert (cfg / "host").read_text() == "sample-box"
        assert (cfg / "default").read_text() == "remote"
        stop()
        print("Offline tour, mouse, deletion, SSH retry/cancel and first local setup OK")
    finally:
        for server in ("tour", "dev-local"):
            try:
                tm("kill-server", server=server)
            except sp.CalledProcessError:
                pass


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as root:
        check(Path(root).resolve())
