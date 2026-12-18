"""Test two independent tmux servers behind one picker without a real SSH host."""
import os
from pathlib import Path
import subprocess as sp
import shutil
import shlex
import tempfile
import time

def run(home):
    def write(path, value):
        path=home/path
        path.parent.mkdir(parents=True,exist_ok=True)
        path.write_text(value)
        return path

    binary=home/".local/bin/dev"
    binary.parent.mkdir(parents=True)
    shutil.copy2(Path(os.environ.get("CARGO_TARGET_DIR", "target"), "release/dev"),binary)
    write(".config/dev/host","example.invalid")
    write(".config/dev/local-name","laptop")
    write(".config/dev/remote-name","workbox")
    write(".config/dev/appearance.toml",'compact=true\nstripes=true\norder="visited"\nreverse=true\n')
    write(".config/dev/workspace",str(home))
    write(".config/dev/agents.toml",'[agents.shell]\ncommand=["/bin/bash","--norc","-i"]\nname="Shell"\ncolor="aabbcc"\n')
    write(".local/libexec/dev-shortcuts.conf",Path("dev-shortcuts.conf").read_text())
    write(".local/bin/ssh",'''#!/bin/bash
while [[ $# -gt 0 && "$1" != ".local/libexec/dev-session" ]]; do shift; done
[[ $# -gt 0 ]] || exit 1
shift
export DEV_SOCKET=workbox
unset TMUX TMUX_PANE
# Real ssh passes the quoted tmux target through the remote shell.
if [[ "$1" == *"'"* ]]; then
    set -- "${1:1:${#1}-2}" "$2"
fi
exec "$HOME/.local/bin/dev" server "$@"
''').chmod(0o700)
    env=dict(os.environ,HOME=str(home),SHELL="/bin/bash",TMUX_TMPDIR=str(home),
             DEV_INITIAL_PICKER="1",DEV_REDUCE_MOTION="1",DEV_NO_FEED="1",
             PATH=str(binary.parent)+":"+os.environ["PATH"])
    for k in ("TMUX","TMUX_PANE","DEV_SOCKET","DEV_HOST","PORT"):
        env.pop(k,None)
    def tm(*args,sock="client"):
        return sp.check_output(["tmux","-L",sock,*args],env=env,text=True,stderr=sp.DEVNULL)
    def screen():
        return tm("capture-pane","-p","-t","test")
    def keys(*args):
        tm("send-keys","-t","test",*args)
        time.sleep(.22)
    def wait(test):
        for _ in range(85):
            if test():return
            time.sleep(.07)
        raise AssertionError(screen()[:1800])
    def contains(word):
        wait(lambda:word in screen())
    def click(label):
        for y,line in enumerate(screen().splitlines(),1):
            if label in line:
                x=line.index(label)+2
                tm("send-keys","-t","test","-l",f"\033[<0;{x};{y}M\033[<0;{x};{y}m")
                return
        raise AssertionError(label)
    def window():
        return tm("display-message","-p","-t","test","#{window_id}").strip()
    def start():
        tm("-f","/dev/null","new-session","-s","test","-d","-x","132","-y","30", "-c",str(home), shlex.quote(str(binary))+"; sleep 50")
        contains("New session")
    def stop():
        tm("kill-session","-t","test")
        time.sleep(.25)
    try:
        tm("-f","/dev/null","new-session","-d","-s","outside","sleep 80",sock="workbox")
        assert tm("display-message","-p","#{socket_path}",sock="workbox").startswith(str(home)+"/")
        tm("new-session","-d","-s","existing","-e","PORT=12677","-c",str(home),"bash --norc -i",";","set-option","-p","-t","existing","@dev-agent","shell",sock="workbox")
        start()
        contains("workbox")
        # Drive a real attached client, so Ctrl-K goes through the installed
        # root key table instead of send-keys bypassing it in the agent pane.
        def attach_client():
            tm("-f","/dev/null","new-session","-d","-x","132","-y","30",
               "env","-u","TMUX","-u","TMUX_PANE","tmux","-L","client",
               "attach-session","-t","test",sock="keyboard")
            wait(lambda:bool(tm("list-clients")))
        def shortcut(key="C-k"):
            def size():
                return tm("display-message","-p","-t","test","#{pane_width}x#{pane_height}")
            original=window()
            before=size()
            tm("send-keys",key,sock="keyboard")
            wait(lambda:window()!=original)
            contains("New session")
            contains("laptop")
            assert destination()==initial_row
            assert "Switch" not in screen() and "HOST" in screen()
            assert size()==before
            return original
        # A report must return to its own picker, even when another window
        # has become tmux's most recently used window.
        picker=window()
        keys("?")
        contains("Drawdown")
        click("Drawdown")
        contains("← Sessions")
        report=window()
        assert report != picker
        keys("/","z","z","z")
        contains("zzz")
        tm("new-window","-t","test:","sleep 30")
        tm("select-window","-t",report)
        click("← Sessions")
        contains("New session")
        assert window()==picker
        keys("?")
        click("Drawdown")
        contains("zzz")
        assert window()==report
        keys("C-k")
        contains("New session")
        assert window()==picker
        tm("select-window","-t",report)
        tm("kill-window","-t",picker)
        keys("C-k")
        contains("New session")
        assert window()==report
        assert not tm("display-message","-p","-t","test","#{@dev-tool}").strip()
        def destination():
            return next(row for row in screen().splitlines() if "New session" in row)
        assert "workbox" in destination()
        initial_row=destination()
        keys("Right")
        assert "laptop" in destination()
        keys("Enter")
        contains("Your workspace")
        contains("Start session")
        keys("Enter")
        wait(lambda:tm("display-message","-p","-t","test","#{@dev-local}").strip()=="1")
        assert tm("list-panes","-a","-F","#{pane_current_command}",sock="dev-local").strip()=="bash"
        attach_client()
        agent=shortcut()
        keys("Right")
        assert "laptop" in destination()
        keys("C-a")
        contains("Shell")
        keys("Escape")
        contains("New session")
        keys("Escape")
        wait(lambda:window()==agent)
        shortcut()
        def visited_first():
            wait(lambda:any("laptop" in row and "Shell in" in row for row in screen().splitlines()))
            sessions=[row for row in screen().splitlines() if "Shell in" in row]
            assert "laptop" in sessions[0] and "—" not in sessions[0]
            assert "workbox" in sessions[1] and "—" in sessions[1]
        visited_first()
        keys("Down","Enter")
        wait(lambda:window()==agent)
        wait(lambda:len(tm("list-windows").splitlines())==2)  # agent and the unrelated window
        stop()
        start()
        contains("laptop")
        contains("workbox")
        assert "HOST" in screen()
        contains("LAST VISITED")
        visited_first()
        keys("Down")
        keys("Right")
        contains("Session details")
        keys("Escape")
        keys("Enter")
        wait(lambda:tm("display-message","-p","-t","test","#{@dev-local}").strip()=="1")
        stop()
        start()
        contains("laptop")
        visited_first()
        keys("Down","C-x")
        contains("Stop laptop")
        keys("Down","Enter")
        # Host monitors stay visible even after the final local tab closes.
        wait(lambda:any("laptop" in row and "Local" in row and "0 sessions" in row
                        for row in screen().splitlines()))
        assert not any("laptop" in row and "Shell" in row for row in screen().splitlines())
        assert "CPU" in screen() and "RAM" in screen()
        assert "workbox" in screen()
        assert "existing" in tm("list-sessions","-F","#{session_name}",sock="workbox")
        # The visible default launches immediately. The SSH stub talks only to the test socket.
        assert "workbox" in destination()
        keys("Home","Enter")
        wait(lambda:len(tm("list-sessions","-F","#{session_name}",sock="workbox").splitlines()) > 2)
        assert "Choose host" not in screen()
        wait(lambda:tm("display-message","-p","-t","test","#{@dev-local}").strip()=="0")
        attach_client()
        remote=shortcut()
        keys("Right","Enter")
        wait(lambda:tm("display-message","-p","-t","test","#{@dev-local}").strip()=="1")
        assert window()!=remote
        assert len(tm("list-windows").splitlines())==2
        local=window()
        for i,expected in enumerate((remote,local,remote,local)):
            tm("send-keys","C-k",sock="keyboard")
            contains("New session")
            if i in (0,1):
                host="workbox" if expected==remote else "laptop"
                wait(lambda:any("▎" in row and host in row and "Shell in" in row for row in screen().splitlines()))
                wait(lambda:len([row for row in screen().splitlines() if "Shell in" in row])==3)
                visible=screen()
                first=next(row for row in visible.splitlines() if "Shell in" in row)
                assert ("laptop" if expected==remote else "workbox") in first,visible
                assert any("▎" in row and host in row and "Shell in" in row for row in visible.splitlines()),visible
            tm("send-keys","Enter",sock="keyboard")
            wait(lambda:window()==expected)
            wait(lambda:len(tm("list-windows").splitlines())==2)
        for which in (local,remote):
            tm("select-window","-t",which)
            tm("send-keys","C-o",sock="keyboard")
            contains("All sessions")
            assert window()!=which
            keys("Escape")
            wait(lambda:window()==which)
        tm("select-window","-t",local)
        print("Ctrl-O opens and dismisses the shared Inbox on both hosts")
        # Ctrl-N must ignore the previous target even after a real switch.
        # Wait for both host feeds so a late update cannot steal focus.
        for origin,other in ((local,remote),(remote,local)):
            assert shortcut("C-n")==origin
            wait(lambda:len([row for row in screen().splitlines() if "Shell in" in row])==3)
            assert "▎" in destination()
            keys("Down","C-n")
            assert "▎" in destination()
            keys("Escape")
            wait(lambda:window()==origin)
            assert len(tm("list-windows").splitlines())==2
            tm("send-keys","C-k",sock="keyboard")
            contains("New session")
            tm("send-keys","Enter",sock="keyboard")
            wait(lambda:window()==other)
            wait(lambda:len(tm("list-windows").splitlines())==2)
        assert shortcut("C-n")==local
        assert "▎" in destination()
        before=len(tm("list-sessions",sock="workbox").splitlines())
        keys("Enter")
        wait(lambda:tm("display-message","-p","-t","test","#{@dev-local}").strip()=="0")
        assert len(tm("list-sessions",sock="workbox").splitlines())==before+1
        print("Ctrl-N selects New session from both hosts, preserves Ctrl-K, and waits for Enter")
        print("Ctrl-K Enter toggled four times between local and remote")
        print("Ctrl-K from local and remote, cancel, reuse, new session OK")
        print("Inline host choice, first-use setup, local attach/close and one-key remote launch OK")
    finally:
        for sock in ("keyboard","client","workbox","dev-local"):
            try:tm("kill-server",sock=sock)
            except sp.CalledProcessError:pass

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as d:
        run(Path(d).resolve())
