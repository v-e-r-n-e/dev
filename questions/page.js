const byId = id => document.getElementById(id)
const view=byId('view'), find=byId('find'), live=byId('live'), list=byId('list'), detail=byId('detail')
const drafts=new Map()
let rows=[], shown=[], current=location.hash.slice(1), busy=false, last='', serial=0, notified=false
function button(text,fn,cls=''){
  const el=node('button',text)
  el.className=cls
  el.onclick=fn
  return el
}
function later(q){return q.status==='open'&&!q.pending&&Number(localStorage.getItem('later:'+q.id))>Date.now()}
function state(q){return later(q)?'later':q.status}
async function request(path,body){
  const res=await fetch('/api/questions'+path,{method:body?'POST':'GET',cache:'no-store',headers:{'X-Questions-Token':'{{TOKEN}}','Content-Type':'application/json'},body:body?JSON.stringify(body):undefined})
  if(!res.ok)throw Error('Request failed')
  return res.json()
}
function select(q){current=q.id;view.value=state(q);render()}
async function act(q,action,body={}){
  if(busy||current!==q.id)return
  busy=true
  try{
    const result=await request('/'+encodeURIComponent(q.id)+'/'+action,body)
    if(action==='undo')drafts.set(q.id,{answer:result.answer,chosen:result.chosen})
    else drafts.delete(q.id)
    await refresh()
  }catch{live.textContent='Could not save. Refresh to check the current status.'}
  finally{busy=false}
}
function render(){
  shown=rows.filter(q=>state(q)===view.value && [q.from,q.topic,q.question,q.context,q.answer].join(' ').toLowerCase().includes(find.value.toLowerCase()))
  const q=shown.find(q=>q.id===current)||shown[0]
  current=q?.id
  list.replaceChildren()
  for(const item of shown){
    const b=button('',()=>select(item),item===q?'active':'')
    b.append(node('small',[item.pending?'Sending':item.blocking?'Waiting':'',item.from,item.topic].filter(Boolean).join('  ·  ')),headline(item.question))
    list.append(b)
  }
  const key=JSON.stringify([q,q&&state(q)])
  if(key===last)return
  last=key
  detail.replaceChildren()
  if(!q){detail.append(node('h2',find.value?'No matches':'Nothing here'));return}
  detail.append(node('small',[q.from,q.topic,q.asked].filter(Boolean).join('  ·  ')),markdown(q.question))
  if(q.context){const d=node('details');d.append(node('summary','Context'),markdown(q.context));detail.append(d)}
  if(q.recommend)detail.append(node('small','Recommended'),markdown(q.recommend))
  if(q.pending){
    detail.append(node('h3','Sending'),markdown(q.pending.chosen),markdown(q.pending.answer),button('Undo',()=>act(q,'undo')),button('Send now',()=>act(q,'send')))
    return
  }
  if(q.status!=='open'){
    detail.append(node('h3',q.status==='answered'?'Answer':'Withdrawn'),markdown(q.chosen),markdown(q.answer||q.reason))
    return
  }
  const draft=drafts.get(q.id)||{chosen:null,answer:''}
  drafts.set(q.id,draft)
  const send=button('Send answer',()=>act(q,'answer',draft),'send')
  const choices=(q.options||[]).map((v,i)=>{
    const b=button('',()=>{draft.chosen=draft.chosen===v?null:v;update()},'choice')
    inline(b,(i+1)+'   '+v)
    detail.append(b)
    return b
  })
  function update(){
    choices.forEach((b,i)=>b.setAttribute('aria-pressed',String(q.options[i]===draft.chosen)))
    send.disabled=!draft.chosen&&!draft.answer.trim()
  }
  const answer=node('textarea')
  answer.placeholder='Reply or add a note…'
  answer.value=draft.answer
  answer.oninput=()=>{draft.answer=answer.value;update()}
  answer.onkeydown=e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.isComposing){e.preventDefault();send.click()}}
  update()
  const actions=node('div')
  actions.className='actions'
  actions.append(send,button(later(q)?'Move to open':'Later · 1 hour',()=>{
    localStorage.setItem('later:'+q.id,String(later(q)?0:Date.now()+3600000));render()
  }))
  detail.append(answer,actions)
}
async function refresh(){
  const id=++serial
  try{
    const data=await request('?status=all&limit=500')
    if(id!==serial)return
    const before=new Set(rows.map(q=>q.id))
    const first=!last
    rows=data.questions
    const target=rows.find(q=>q.id===current)
    if(first&&target)view.value=state(target)
    if(!first&&notified&&rows.some(q=>!before.has(q.id)&&state(q)==='open'))new Notification('Dev · New question')
    for (const q of rows)if(q.status!=='open')drafts.delete(q.id)
    render()
    live.textContent=rows.filter(q=>state(q)==='open').length+' open'
  }catch{live.textContent='Offline · retrying'}
}
view.onchange=find.oninput=render
byId('notify').onclick=async()=>{
  if('Notification' in window)notified=!notified && (await Notification.requestPermission())==='granted'
  byId('notify').textContent=notified?'Mute':'Notify'
}
window.onhashchange=()=>{const q=rows.find(q=>q.id===location.hash.slice(1));if(q){find.value='';select(q)}}
window.addEventListener('keydown',e=>{
  if(e.metaKey||e.ctrlKey||e.altKey||e.target.matches('input,textarea,select,button'))return
  const i=shown.findIndex(q=>q.id===current)
  if(e.key==='j'&&shown[i+1])select(shown[i+1])
  if(e.key==='k'&&shown[i-1])select(shown[i-1])
  if(/^[1-9]$/.test(e.key))detail.querySelectorAll('.choice')[Number(e.key)-1]?.click()
  if(e.key==='Enter'&&!e.repeat)detail.querySelector('.send')?.click()
})
refresh()
const events=new EventSource('/api/events')
events.addEventListener('change',refresh)
events.addEventListener('hello',e=>{if(JSON.parse(e.data).boot!=='{{BOOT}}')location.reload()})
setInterval(refresh,15000)
