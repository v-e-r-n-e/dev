"""Run the installers in a disposable home. No login jobs or provider processes."""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile


def verify(home):
    tools = home / "tools"
    tools.mkdir()
    fake = tools / "systemctl"
    fake.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> "$HOME/units"\n')
    fake.chmod(0o700)
    target = Path(os.environ.get("CARGO_TARGET_DIR", "target")).resolve()
    env = dict(HOME=str(home), PATH=str(tools) + ":" + os.environ["PATH"],
               SHELL="/bin/bash", TERM="xterm-256color", LANG="C.UTF-8",
               CARGO_NET_OFFLINE="true", CARGO_TARGET_DIR=str(target),
               RUSTUP_HOME=os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup")),
               CARGO_HOME=os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")),
               DEV_SOCKET="installer", TMUX_TMPDIR=str(home))
    assert shutil.which("systemctl", path=env["PATH"]) == str(fake)
    client = home / ".local/bin/dev"
    helper = home / ".local/libexec/dev-session"
    cfg = home / ".config/dev"
    binary = (target / "release/dev").read_bytes()
    sp.run(["./install", "client"], env=env, check=True)
    assert client.read_bytes() == binary
    assert not helper.exists() and not (home / "units").exists()
    demo = json.loads(sp.check_output([client, "agents", "--demo", "--json"], env=env))
    assert demo["demo"] and len(demo["agents"]) == 4
    assert not (home / ".local/state/dev").exists()
    if sys.platform != "linux":
        return

    def tm(*args):
        return sp.check_output(["tmux", "-L", env["DEV_SOCKET"], *args], text=True, env=env).strip()

    try:
        tm("-f", "/dev/null", "new-session", "-d", "-s", "fixture", "sleep 60")
        assert tm("display-message", "-p", "#{socket_path}").startswith(str(home) + "/")
        sp.run(["./install", "host"], env=env, check=True)
        assert helper.read_bytes() == binary
        assert (cfg / "workspace").read_text() == "~/projects\n"
        assert (home / "projects").is_dir() and not (home / "wiki").exists()
        assert (home / "units").read_text().splitlines() == [
            "--user daemon-reload", "--user enable --now dev-ready.timer"]
        data = json.loads(sp.check_output([helper, "picker"], env=env))
        assert data["tabs"] == [] and data["agents"] and data["workspace"] == "~/projects"
        assert all(a["warm"] == 0 for a in data["agents"])
        assert tm("list-sessions", "-F", "#{session_name}") == "fixture"
        for path in (cfg / "agents.toml", cfg / "tmux.conf"):
            assert path.stat().st_mode & 0o777 == 0o600
            with path.open("a") as f:
                f.write("\n# custom configuration\n")
        (cfg / "workspace").write_text("~")
        sp.run(["./install", "host"], env=env, check=True)
        assert (cfg / "workspace").read_text() == "~"
        assert all("custom configuration" in (cfg / p).read_text() for p in ("agents.toml", "tmux.conf"))
        assert tm("list-sessions", "-F", "#{session_name}") == "fixture"
        # An older install with no workspace file implicitly starts in ~/wiki.
        (cfg / "workspace").unlink()
        (home / "wiki").mkdir()
        sp.run(["./install", "host"], env=env, check=True)
        assert (cfg / "workspace").read_text() == "~/wiki\n"
        print("Fresh install, offline directory, no auto-launch and legacy config preservation OK")
    finally:
        sp.run(["tmux", "-L", env["DEV_SOCKET"], "kill-server"], env=env, stderr=sp.DEVNULL)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(Path(tmp).resolve())
