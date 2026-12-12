"""Capture the real offline demo through a private tmux server and render its cells."""
from pathlib import Path
import os,re,subprocess as sp,time,shlex
from PIL import Image,ImageDraw,ImageFont
font=ImageFont.truetype(os.environ.get("DEV_FONT","/System/Library/Fonts/Menlo.ttc"),22)
cell,leading=14,31
base=(13,27,36)
socket="dev-doc-"+str(os.getpid())
def tm(*args):
    return sp.check_output(['tmux','-L',socket,*args],text=True)
def launch(name,w,h,mode):
    cmd='env -u NO_COLOR DEV_REDUCE_MOTION=1 '+shlex.quote(str(Path('target/release/dev').resolve()))+' '+mode
    tm('-f','/dev/null','new-session','-d','-s',name,'-x',str(w),'-y',str(h),cmd)
    time.sleep(.3)
def grab(session,path,w,h,*keys):
    for key in keys:
        tm('send-keys','-t',session,key)
        time.sleep(.18)
    raw=tm('capture-pane','-e','-N','-p','-t',session)
    assert '\033[' in raw and ('lunar map' in raw or 'lunar' in raw or 'Inbox' in raw or 'Switch' in raw)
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
    launch('picker',110,31,'--demo')
    grab('picker','picker',110,31)
    grab('picker','actions',110,31,'Down','Right')
    tm('send-keys','-t','picker','Escape')
    time.sleep(.2)
    tm('send-keys','-t','picker','Home')
    time.sleep(.2)
    grab('picker','agents',110,31,'C-a')
    grab('picker','inbox',110,31,'Escape','C-o')
    grab('picker','parallel',110,31,'Escape','C-p','Enter','Down','Enter')
    grab('picker','switch',110,31,'Escape','C-k','o','r','b')
    launch('rail',29,23,'--demo-tabs')
    grab('rail','tabs',29,23,'Down')
finally:
    tm('kill-server')
