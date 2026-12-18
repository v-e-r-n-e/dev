// Build only inert DOM. Agent text never becomes HTML, CSS or a navigable URL.
function node(tag, text) {
  const el = document.createElement(tag)
  if (text != null) el.textContent = text
  return el
}
function inline(el, text) {
  const tokens = /(\x60[^\x60\n]+\x60|\*\*[^*\n]+\*\*|__[^_\n]+__|\*[^*\n]+\*|~~[^~\n]+~~|!?\[[^\]]+\]\([^)]+\))/g
  for (const [i, part] of text.split(tokens).entries()) {
    if (i % 2 === 0) el.append(part)
    else if (part.includes('](') && /^!?\[/.test(part)) el.append(part.slice(part.indexOf('[')+1, part.indexOf(']')))
    else {
      const tag = {'**':'strong','__':'strong','~~':'del'}[part.slice(0,2)] || (part.startsWith('*') ? 'em' : 'code')
      const n = tag === 'strong' || tag === 'del' ? 2 : 1
      el.append(node(tag,part.slice(n,-n)))
    }
  }
  return el
}
function markdown(text) {
  const box = node('div')
  let pre, list, table, paragraph
  const lines = String(text || '').replace(/\r/g,'').split('\n')
  for (const [i,s] of lines.entries()) {
    if (/^\s*(\x60{3}|~~~)/.test(s)) {
      if (pre) pre = null
      else { pre=node('pre'); box.append(pre) }
      paragraph=list=table=null
      continue
    }
    if (pre) {pre.append(s+'\n');continue}
    if (s.includes('|') && (table || /^\s*\|?\s*:?-{3}/.test(lines[i+1]||''))) {
      if (/^\s*\|?\s*:?-{3}/.test(s)) continue
      const tr=node('tr')
      for (const part of s.trim().replace(/^\||\|$/g,'').split('|')) tr.append(inline(node(table?'td':'th'),part.trim()))
      if (!table) {table=node('table'); box.append(table)}
      table.append(tr)
      list=paragraph=null
      continue
    }
    table=null
    const item=s.match(/^\s*([-+*]|\d+\.)\s+(.+)/)
    if (item) {
      const type=/^\d/.test(item[1])?'ol':'ul'
      if (!list || list.localName!==type) {list=node(type);box.append(list)}
      list.append(inline(node('li'),item[2]));paragraph=null;continue
    }
    list=null
    const head=s.match(/^(#{1,6}|>)\s+(.*)/)
    if (head) {box.append(inline(node(head[1]==='>'?'blockquote':'h3'),head[2]));paragraph=null}
    else if (!s.trim()) paragraph=null
    else {
      if (!paragraph) {paragraph=node('p');box.append(paragraph)}
      else paragraph.append(/  $/.test(lines[i-1])?node('br'):' ')
      inline(paragraph,s)
    }
  }
  return box
}
function headline(s) {
  const text=inline(node('span'),String(s || '')).textContent.replace(/\s+/g,' ').trim()
  const question=text.match(/(?:^|[.!] )([^?]+?\?)/)?.[1] || text
  const short=question.split('. ').pop() || question
  return short.length>78 ? short.slice(0,75).trimEnd()+'…' : short
}
