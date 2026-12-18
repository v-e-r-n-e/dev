"""End-to-end Dev smoke test with private tmux sockets and fake agents.

Run python3 tests/terminal.py after cargo build --release. No system clipboard,
login credentials or model providers are used.
"""
import base64
import json
import os
from pathlib import Path
import shlex
import subprocess as sp
import sys
import tempfile
import time

binary = Path(os.environ.get("CARGO_TARGET_DIR", "target"), "release/dev").resolve()
png = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")
profiles = ("codex", "claude", "opencode", "pi", "agy", "custom", "shell")


def wait_for(test):
    for _ in range(80):
        if test():
            return
        time.sleep(.05)
    raise AssertionError(test)


def verify(home, local):
    inner = f"dev-test-{os.getpid()}-{int(local)}-inner"
    outer = f"dev-test-{os.getpid()}-{int(local)}-outer"
    env = dict(os.environ, HOME=str(home), SHELL="/bin/bash", DEV_SOCKET=inner,
               DEV_NO_FEED="1", DEV_REDUCE_MOTION="1", TERM="xterm-256color")
    for key in ("TMUX", "TMUX_PANE", "DEV_HOST", "DEV_INITIAL_PICKER"):
        env.pop(key, None)
    cfg = home / ".config/dev"
    if local:
        cfg /= "local"
    cfg.mkdir(parents=True)
    (cfg / "workspace").write_text(str(home))
    stub = home / "agent.py"
    stub.write_text("""import os,tty,sys
tty.setraw(0)
os.write(1,b'\\x1b[?2004hStand-in ready')
with open(sys.argv[1], 'wb', buffering=0) as record:
    while True:
        record.write(os.read(0,4096))
""")
    profiles_txt = []
    for key in profiles:
        command = [sys.executable, str(stub), str(home/key)]
        if key == "shell":
            command = ["/bin/bash", "--norc", "--noprofile", "-i"]
        profiles_txt.append(f"[agents.{key}]\nname='{key}'\ncolor='aaaaaa'\ncommand={json.dumps(command)}\n")
    (cfg / "agents.toml").write_text("\n".join(profiles_txt))
    for tool in ("ssh", "systemctl"):
        trap = home / tool
        trap.write_text('#!/bin/sh\ntouch "$HOME/unexpected"\nexit 1\n')
        trap.chmod(0o700)
    env["PATH"] = str(home) + ":" + env["PATH"]

    def tm(*args, sock=outer):
        return sp.check_output(["tmux", "-L", sock, *args], env=env, text=True,
                               stderr=sp.DEVNULL).strip()

    engine = [str(binary), "--local-server" if local else "server"]
    try:
        if not local:
            tm("-f", "/dev/null", "new-session", "-d", "-s", "empty", "sleep 120", sock=inner)
        for key in profiles:
            response = sp.check_output([*engine, "rpc"], env=env,
                                       input=json.dumps(dict(action="open", agent=key)).encode())
            data = json.loads(response)
            assert "error" not in data, data
            port = str(data["port"])
            target = data["target"]
            tm("-f", "/dev/null", "new-session", "-d", "-s", key, "-x", "105", "-y", "25",
               shlex.join(["env", "-u", "TMUX", "-u", "TMUX_PANE", *engine, target, port]))
            def screen():
                return tm("capture-pane", "-p", "-t", key)
            if key != "shell":
                wait_for(lambda: (home/key).exists() and "Stand-in ready" in screen())
            else:
                wait_for(lambda: len(screen()) > 0)
            send = [*engine, "paste", port]
            assert sp.run(send, env=env, input=b"invalid", stderr=sp.DEVNULL).returncode != 0
            sp.run(send, env=env, input=png, check=True)
            cache = home / ".cache" / ("dev-paste-local" if local else "dev-paste")
            if key == "shell":
                wait_for(lambda: ".png" in screen())
            else:
                wait_for(lambda: (home/key).read_bytes().endswith(b"\x1b[201~"))
                payload = (home/key).read_bytes()
                assert payload.startswith(b"\x1b[200~") and b"\r" not in payload and b"\n" not in payload
                path = Path(os.fsdecode(payload[6:-6]))
                assert path.parent == cache and path.read_bytes() == png
                assert path.stat().st_mode & 0o777 == 0o600
            tm("detach-client", "-s", target.split(":")[0], sock=inner)
            assert sp.run(send, env=env, input=png, stderr=sp.DEVNULL).returncode != 0
            print(engine[-1], key, "ok", flush=True)
        assert not (home / "unexpected").exists()
    finally:
        for sock in (outer, inner):
            try:
                tm("kill-server", sock=sock)
            except sp.CalledProcessError:
                pass


if __name__ == "__main__":
    for local in (True, False):
        with tempfile.TemporaryDirectory() as root:
            verify(Path(root).resolve(), local)
