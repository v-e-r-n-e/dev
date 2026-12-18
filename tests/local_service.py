"""Use the installed helper from a terminal on the host, without SSH or systemd."""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
import time


def verify(home):
    cfg = home / ".config/dev"
    lib = home / ".local/libexec"
    client = home / ".local/bin/dev"
    for folder in (cfg, lib, client.parent, home / "wiki"):
        folder.mkdir(parents=True)
    shutil.copy2(Path(os.environ.get("CARGO_TARGET_DIR", "target"), "release/dev"), client)
    helper = lib / "dev-session"
    helper.symlink_to(client)
    shutil.copy2("dev-shortcuts.conf", lib)
    (cfg / "local-service").touch()
    shell = ["/bin/sh", "-c", "echo shared-$DEV_CLIENT-$PORT; exec /bin/sh -i"]
    (cfg / "agents.toml").write_text(
        '[agents.shell]\nname="Shell"\ncolor="aabbcc"\ncommand=' + json.dumps(shell) + "\n"
    )
    for name in ("ssh", "systemctl"):
        trap = client.parent / name
        trap.write_text('#!/bin/sh\ntouch "$HOME/unexpected"\nexit 1\n')
        trap.chmod(0o700)
    # All tmux sockets, including the disposable shortcut server, stay under home.
    env = dict(HOME=str(home), SHELL="/bin/sh", TERM="xterm-256color", LANG="C.UTF-8",
               TMUX_TMPDIR=str(home), DEV_SOCKET="fixture", DEV_REDUCE_MOTION="1",
               DEV_NO_FEED="1", PATH=str(client.parent) + ":" + os.environ["PATH"])

    def tm(*args, sock="terminal"):
        return sp.check_output(["tmux", "-L", sock, *args], env=env, text=True).strip()

    def snapshot():
        return json.loads(sp.check_output([helper, "picker"], cwd=home, env=env))["tabs"]

    def wait_for(label):
        for _ in range(120):
            screen = tm("capture-pane", "-p")
            if label in screen:
                return screen
            time.sleep(.05)
        raise AssertionError((label, screen))

    try:
        tm("-f", "/dev/null", "new-session", "-d", "-s", "anchor", "sleep 90", sock="fixture")
        assert tm("display-message", "-p", "#{socket_path}", sock="fixture").startswith(str(home) + "/")
        # Simulate a shell previously opened over SSH, using the host API.
        sp.run([helper, "rpc"], input=b'{"action":"open","agent":"shell"}',
               env=env, cwd=home, stdout=sp.PIPE, check=True)
        original, = snapshot()
        tm("-f", "/dev/null", "new-session", "-d", "-x", "132", "-y", "32",
           "-c", str(home), "env", "-u", "TMUX", "-u", "TMUX_PANE", str(client), "--local")
        assert original["task"] in wait_for("New session")
        tm("send-keys", "Down", "Enter")
        label = f"shared-SSH-{original['port']}"
        wait_for(label)
        assert label in tm("capture-pane", "-pt", original["target"], sock="fixture")
        tm("send-keys", "C-k")
        wait_for("New session")
        tm("send-keys", "Escape")
        wait_for(label)
        tm("send-keys", "C-n")
        wait_for("New session")
        tm("send-keys", "Enter")
        wait_for("shared-SSH-")
        current = snapshot()
        assert len(current) == 2 and original["target"] in {t["target"] for t in current}
        assert all(12000 <= t["port"] < 32000 for t in current)
        other, = [t for t in current if t["target"] != original["target"]]
        wait_for(f"shared-SSH-{other['port']}")
        # A stale shortcut or missing installation must never fall back to a
        # private pool, even if a target and port happen to match there.
        join = [client, "--local", "--join", original["target"], str(original["port"])]
        def refused(reason, **settings):
            result = sp.run(join, env=dict(env, TMUX="test", **settings),
                            text=True, capture_output=True, timeout=4)
            assert result.returncode != 0 and reason in result.stderr, result

        refused("Local service changed", DEV_EXPECTED_LOCAL="local")
        helper.unlink()
        refused("needs ~/.local/libexec/dev-session")
        assert not (cfg / "local/agents.toml").exists()
        assert not (home / "unexpected").exists()
        assert not list(home.glob("tmux-*/dev-local"))
        print("Existing and new sessions share the service, including Ctrl-K and Ctrl-N")
    finally:
        for path in home.glob("tmux-*/*"):
            if path.is_socket():
                sp.run(["tmux", "-S", path, "kill-server"], env=env, stderr=sp.DEVNULL)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as root:
        verify(Path(root).resolve())
