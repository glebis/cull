// Runs only in the isolated example. No system-wide input or screen access.
if(window.top===window && location.hostname==='127.0.0.1'){
 // WebKit throttles timers in occluded windows. Wake only the example driver.
 let wake;
 window.__proofStep=()=>{const f=wake;wake=null;if(f)f();};
 const sleep=async t=>{for(let k=0;k<Math.ceil(t/150);k++)await new Promise(r=>{wake=r;});};
 const invoke=(cmd,p)=>window.__TAURI_INTERNALS__.invoke(cmd,p);
 const report=async(message,done=false)=>{document.title=(done?'DONE ':'PROOF ')+message;await sleep(150);};
 document.title='fixture ready';const oldFetch=window.fetch.bind(window);
 window.fetch=async(url,init)=>{
   if(!String(url).startsWith('/__develop/'))return oldFetch(url,init);
   const args=JSON.parse(init.body),cmd=url.split('/').pop();
   try{
     if(cmd==='develop_master')return new Response(await invoke(cmd,args));
     return new Response(await invoke('develop_source',{route:args.route||'compat'}));
   }catch(e){return new Response(String(e),{status:409});}
 };
 const q=s=>document.querySelector(s);
 async function wait(fn,what){
   for(let i=0;i<(what==="write"?350:70);i++){const x=fn();if(x)return x;await sleep(150);}
   throw Error(what+' '+(q('dialog[data-develop]')?.innerText||'no editor').slice(-260));
 }
 const button=label=>[...document.querySelectorAll('dialog[data-develop] button,.develop-button')].find(x=>(x.getAttribute('aria-label')||x.innerText.trim())===label&&!x.disabled);
 async function click(label){document.title="Click "+label;(await wait(()=>button(label),label)).click();await sleep(200);}
 function set(label,v){const el=q('[aria-label="'+label+'"]');el.value=v;for(const t of ['input','change'])el.dispatchEvent(new Event(t,{bubbles:true}));}
 async function test(index){
   window.dispatchEvent(new KeyboardEvent('keydown',{key:'1',code:'Digit1',metaKey:true,bubbles:true}));
   const item=await wait(()=>document.querySelectorAll('.thumb')[index],'Grid');
   item.click();item.dispatchEvent(new MouseEvent('dblclick',{bubbles:true,detail:2}));await click('Develop');
   await wait(()=>q('dialog[data-develop] canvas:not([hidden])'),'canvas');
   await report(q('dialog[data-develop] footer').innerText);

   await click('Export…');
   await click(index?'JPEG':'TIFF 16');
   if(index)await click('Portrait 3:4');else {await click('Print');await click('A4');}
   const name=index?'portrait':'print',label=index?'Export JPEG copy':'Export TIFF copy';
   set('Copy name',name); await click(label);
   const status=()=>q('dialog[data-develop] [role=status]')?.innerText;
   const saved=await wait(()=>status()||null,'write');
   await report(saved);
   if(!saved.includes('Saved ')||!saved.includes(index?'1080 × 1440':'2480 × 3508'))throw Error('Size mismatch');
   await click(label);await wait(()=>status()?.includes('Name taken'),'no-clobber');
   await report('collision rejected');await click('Done');await sleep(400);
 }
 (async()=>{
   try{await sleep(1200);await report('WKWebView ready');await test(0);await test(1);await report('PASS',true);}
   catch(e){document.title=String(e);await report(String(e),true);}
 })();
}
