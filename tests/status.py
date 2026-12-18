from pathlib import Path
import os,subprocess as sp,time
env=dict(os.environ,TERM='xterm-256color')
for key in ['TMUX','TMUX_PANE']:env.pop(key,None)
base='dev-bar-'+str(os.getpid())
def tm(*args,sock=base):
 return sp.check_output(['tmux','-L',sock,*args],text=True,env=env)
try:
 tm('-f',str(Path('tmux.conf').resolve()),'new-session','-d','-s','sample','sleep 45')
 for k,v in [('last','Refine orbit map'),('agent','claude'),('state','Working'),('host','workbox')]:
  tm('set-option','-p','-t','sample','@dev-'+k,v)
 tm('-f','/dev/null','new-session','-d','-x','117','-y','30','env -u TMUX tmux -L '+base+' attach -t sample',sock=base+'-outer')
 time.sleep(.5)
 out=tm('capture-pane','-p',sock=base+'-outer')
 print(out.strip()[-150:])
 assert all(k in out for k in ['workbox','Refine orbit map','claude','Working'])
 for count in (1,2,0):
  tm('set-option','-g','@dev-questions',str(count),';','set-option','-g','@dev-pulse',str(int(count>0)))
  time.sleep(.3)
  row=tm('capture-pane','-p',sock=base+'-outer').strip().splitlines()[-1]
  assert 'Refine orbit map' in row and 'Working' in row,row
  if count: assert ('● 1 question' if count==1 else '● 2 questions') in row,row
  else: assert 'question' not in row,row
 tm('set-option','-p','-t','sample','@dev-last','An especially long project title for the smaller terminal test')
 tm('set-option','-p','-t','sample','@dev-state','Needs approval')
 tm('set-option','-p','-t','sample','@dev-unread','12')
 tm('set-option','-pF','-t','sample','@dev-mail-pid','#{pane_pid}')
 tm('set-option','-g','@dev-questions','2')
 for width in (96,76,47):
  tm('resize-window','-x',str(width),'-y','30',sock=base+'-outer')
  time.sleep(.25)
  status=tm('capture-pane','-p',sock=base+'-outer').strip().splitlines()[-1]
  print(status)
  assert 'workbox' in status and 'An espec' in status and '✉ 12' in status and '● 2' in status
  assert ('claude' in status)==(width>=65)
  assert ('Needs approval' in status)==(width>=88)
 tm('set-option','-p','-t','sample','@dev-mail-pid','0')
 time.sleep(.25)
 assert '✉' not in tm('capture-pane','-p',sock=base+'-outer').strip().splitlines()[-1]
finally:
 for sock in [base,base+'-outer']:sp.run(['tmux','-L',sock,'kill-server'],env=env,stderr=sp.DEVNULL)
