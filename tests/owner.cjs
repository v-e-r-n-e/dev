const {chromium}=require('playwright'),fs=require('node:fs'),assert=require('node:assert/strict')
;(async()=>{
 const browser=await chromium.launch({executablePath:process.env.CHROME,headless:true})
 try{
 const tab=await browser.newPage()
 const read=file=>fs.readFileSync('questions/page.'+file,'utf8')
 const html=read('html').replace('/*SCRIPT*/',()=>read('js').replace(/^/m,fs.readFileSync('questions/page-text.js','utf8')+'\n')).replace('/*STYLE*/',read('css')).replaceAll('{{NONCE}}','sample')
 const q={id:'example',from:'Sample',question:'Some intro. **Export** as `PNG`?',context:'- alpha\n- beta\n\n```js\n  let x = 1\n```\n<img src=x onerror=alert()>',options:['Yes','No'],status:'open'}
 let errors=[],calls=[]
 tab.on('pageerror',e=>errors.push(String(e)))
 await tab.route('**/*',async r=>{
 const request=r.request(),url=new URL(request.url())
 assert.equal(url.hostname,'mock.invalid')
 if(url.pathname==='/')return r.fulfill({body:html,contentType:'text/html',headers:{'Content-Security-Policy':"default-src 'none'; script-src 'nonce-sample'; style-src 'nonce-sample'; connect-src 'self'"}})
 if(url.pathname==='/api/events')return r.fulfill({status:204})
 if(request.method()==='POST'){
   const body=request.postDataJSON()
   calls.push(url.pathname)
   if(url.pathname.endsWith('/answer')){q.pending={...body,until:Date.now()/1000+10};return r.fulfill({json:{pending:true}})}
   if(url.pathname.endsWith('/undo')){let saved=q.pending;delete q.pending;return r.fulfill({json:saved})}
 }
 return r.fulfill({json:{questions:[q]}})
 })
 await tab.goto('http://mock.invalid/#example')
 tab.setDefaultTimeout(2500)
 await tab.locator('.choice').first().waitFor()
 assert.equal(await tab.locator('img').count(),0)
 assert.equal(await tab.locator('pre').textContent(),'  let x = 1\n')
 assert.equal(await tab.locator('li').count(),2)
 assert.equal(await tab.locator('code').textContent(),'PNG')
 assert(!((await tab.locator('aside').textContent()).includes('Some intro')))
 await tab.locator('.choice').last().click()
 await tab.locator('textarea').fill('Note')
 await tab.locator('.send').click()
 await tab.getByText('Undo',{exact:true}).click()
 await tab.locator('textarea').waitFor()
 assert.equal(await tab.locator('textarea').inputValue(),'Note')
 assert.equal(await tab.locator('[aria-pressed=true]').textContent(),'2   No')
 await tab.setViewportSize({width:360,height:720})
 assert(await tab.evaluate(()=>document.body.scrollWidth<=innerWidth))
 assert.deepEqual(errors,[])
 assert.deepEqual(calls,['/api/questions/example/answer','/api/questions/example/undo'])
 console.log('Owner fixture passed. Narrow layout, Markdown, raw HTML, submit, undo and draft restoration.')
 }finally{await browser.close()}
})().catch(err=>{console.error(err);process.exitCode=1})
