"""Changing the saved SSH destination cannot redirect a close from an open picker."""
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time


def verify(home):
    binary = Path(os.environ.get("CARGO_TARGET_DIR", "target"), "release/dev").resolve()
    config = home / ".config/dev"
    config.mkdir(parents=True)
    host = config / "host"
    host.write_text("first.invalid")
    snapshot = {"tabs": [{"target": "$0:@0", "port": 12000, "task": "First task",
                          "name": "first:0", "agent": "shell", "program": "Shell"}]}
    (home / "snapshot").write_text(json.dumps(snapshot) + "\n")
    ssh = home / "ssh"
    ssh.write_text("""#!/bin/sh
echo "$*" >> "$HOME/requests"
case "$*" in
  *dashboard) cat "$HOME/snapshot"
      while read -r request; do
          case "$request" in
            refresh) cat "$HOME/snapshot" ;;
            *) echo '[null,null,null]' ;;
          esac
      done ;;
  *) exit 1 ;;
esac
""")
    ssh.chmod(0o700)
    env = dict(os.environ, HOME=str(home), DEV_NO_FEED="1", TERM="xterm-256color",
               SHELL="/bin/sh", PATH=str(home) + ":" + os.environ["PATH"])
    for name in ("TMUX", "TMUX_PANE", "DEV_HOST", "DEV_EXPECTED_HOST"):
        env.pop(name, None)

    def tm(*args):
        return sp.check_output(["tmux", "-S", str(home / "test"), *args],
                               env=env, text=True, stderr=sp.DEVNULL)

    def wait_for(label):
        for _ in range(80):
            screen = tm("capture-pane", "-p")
            if label in screen:
                return
            time.sleep(.05)
        raise AssertionError(screen)

    try:
        tm("-f", "/dev/null", "new-session", "-d", "-x", "120", "-y", "26",
           str(binary), "--remote")
        wait_for("First task")
        tm("send-keys", "Down", "C-x")
        wait_for("Stop first.invalid")
        host.write_text("second.invalid")
        tm("send-keys", "Down", "Enter")
        wait_for("SSH destination changed")
        requests = (home / "requests").read_text()
        assert "second.invalid" not in requests and "close-picker" not in requests
    finally:
        tm("kill-server")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(Path(tmp).resolve())
    print("SSH destination drift refused before close")
