"""Capture the real offline demo through a private tmux server and render its cells."""
from pathlib import Path
import os,re,subprocess as sp,time,shlex,tempfile
from PIL import Image,ImageDraw,ImageFont
font=ImageFont.truetype(os.environ.get("DEV_FONT","/System/Library/Fonts/Menlo.ttc"),22)
cell,leading=14,31
base=(13,27,36)
scratch=tempfile.TemporaryDirectory(prefix="dev-doc-")
socket=str(Path(scratch.name)/"tmux.sock")
env=dict(HOME=scratch.name,PATH=os.environ["PATH"],TERM="xterm-256color",
         LANG=os.environ.get("LANG") or "en_US.UTF-8",DEV_REDUCE_MOTION="1")
def tm(*args):
    return sp.check_output(['tmux','-S',socket,*args],text=True,env=env)
def launch(name,w,h,mode):
    if mode not in ("--tour", "--demo", "--demo-tabs", "stats --demo", "questions --demo", "drawdown --demo"):
        raise ValueError("Only offline demo captures are allowed")
    cmd=shlex.quote(str(Path("target/release/dev").resolve()))+" "+mode
    tm('-f','/dev/null','new-session','-d','-s',name,'-x',str(w),'-y',str(h),cmd)
    time.sleep(.3)
def grab(session,path,w,h,*keys):
    for key in keys:
        tm('send-keys','-t',session,key)
        time.sleep(.18)
    raw=tm('capture-pane','-e','-N','-p','-t',session)
    expected={"welcome":"Welcome to Dev", "setup":"Your workspace", "stats":"183.2%", "tokens":"By provider", "drawdown":"$24.20", "questions":"Which format"}
    if '\033[' not in raw or expected.get(path, 'lunar' if path != 'inbox' else 'Inbox') not in raw:
        raise RuntimeError(f"Missing demo marker for {path}")
    if path == 'compact' and 'Shell in atlas' not in raw:
        raise RuntimeError("Compact session list is incomplete")
    image=Image.new("RGB",(w*cell,h*leading),base)
    draw=ImageDraw.Draw(image)
    fg,bg=(239,248,245),base
    for y,row in enumerate(raw.splitlines()):
        x=0
        for token in re.split(r'(\x1b\[[0-9;]*m)',row):
            if token.startswith('\x1b['):
                flags=[int(n or '0') for n in token[2:-1].split(';')]
                while flags:
                    code=flags.pop(0)
                    if code in (0,39):fg=(239,248,245)
                    if code in (0,49):bg=base
                    if code in (38,48):
                        assert flags.pop(0)==2
                        rgb=tuple(flags[:3]);flags=flags[3:]
                        if code==38:fg=rgb
                        else:bg=rgb
            else:
                for ch in token:
                    left,top=x*cell,y*leading
                    draw.rectangle((left,top,left+cell-1,top+leading-1),fill=bg)
                    draw.text((left+cell//2,top+leading//2),ch,anchor="mm",font=font,fill=fg)
                    x+=1
    image.save(Path("docs")/(path+".png"),optimize=True)
Path("docs").mkdir(exist_ok=True)
try:
    launch('tour',94,25,'--tour')
    grab('tour','welcome',94,25)
    grab('tour','setup',94,25,'Enter')
    tm('send-keys','-t','tour','Enter')
    time.sleep(.25)
    grab('tour','destinations',94,25,'Right')
    launch('picker',110,25,'--demo')
    grab('picker','picker',110,25)
    grab('picker','actions',110,25,'Down','Right')
    tm('send-keys','-t','picker','Escape')
    time.sleep(.2)
    tm('send-keys','-t','picker','Home')
    time.sleep(.2)
    grab('picker','agents',110,25,'C-a')
    grab('picker','inbox',110,25,'Escape','C-o')
    grab('picker','parallel',110,25,'Escape','C-p','Enter','Down','Enter')
    grab('picker','switch',110,25,'Escape','C-k','o','r','b')
    launch('dense',106,25,'--demo')
    for label in ('Use compact rows', 'Show zebra stripes'):
        tm('send-keys','-t','dense','Right')
        time.sleep(.18)
        for target in ('Appearance…', label):
            for _ in range(18):
                menu=tm('capture-pane','-p','-t','dense')
                if any(target in row and '▎' in row for row in menu.splitlines()):
                    break
                tm('send-keys','-t','dense','Down')
                time.sleep(.08)
            else:
                raise RuntimeError(target)
            tm('send-keys','-t','dense','Enter')
            time.sleep(.18)
    tm('resize-window','-t','dense','-x','106','-y','18')
    time.sleep(.2)
    grab('dense','compact',106,18)
    launch('rail',29,23,'--demo-tabs')
    grab('rail','tabs',29,23,'Down')
    launch('decision',118,28,'questions --demo')
    grab('decision','questions',118,28,'c','a','n','v','a','s','Enter')
    for tool in ('stats','drawdown'):
        height = 29
        launch(tool,118,height,tool+' --demo')
        grab(tool,tool,118,height)
        if tool=='drawdown':grab(tool,'tokens',118,height,'t')
finally:
    sp.run(['tmux','-S',socket,'kill-server'],env=env,stderr=sp.DEVNULL)
    scratch.cleanup()
