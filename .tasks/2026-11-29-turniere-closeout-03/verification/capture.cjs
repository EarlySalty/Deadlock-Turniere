const {chromium}=require('/home/nathanael/Documents/claude-config/tools/sichtpruefung/node_modules/playwright-core');
const fs=require('fs');
const [port,app,out]=process.argv.slice(2);const base='http://127.0.0.1:'+app+'/turnier';
const probe=fs.readFileSync(__dirname+'/probe.js','utf8');
const only=(process.env.ONLY||'').split(',').filter(Boolean);
const report={};
const T1='Unzerbrechlichewintersturmlegendenmannsc';
const T2='Abendrotschattenjägerundnebelwandererbun';
async function settle(page,text){await page.getByText(text).filter({visible:true}).first().waitFor({timeout:20000});await page.waitForTimeout(900);}
async function shot(page,key,width,full){
  const r=await page.evaluate(probe);report[key+'-'+width]=r;
  await page.screenshot({path:`${out}/${key}-${width}.png`,fullPage:!!full,timeout:20000});
  console.log(key,width,'scroll',r.scroll,'vw',r.width,'overflow',r.overflow.length,'overridden',r.overridden.length,'layered',r.layeredRules,JSON.stringify(r.own||''),JSON.stringify(r.memberLi||''));
}
async function domClick(p,label){
  for(let i=0;i<20;i++){
   const hit=await p.evaluate(t=>{const b=[...document.querySelectorAll('button')].find(x=>x.textContent.trim()===t&&!x.disabled);if(b){b.click();return true}return false},label);
   if(hit)return;await p.waitForTimeout(500);
  }
  throw Error('no button '+label);
}
async function claimReady(p){
  await domClick(p,'Captain übernehmen');await p.waitForTimeout(1200);
  await domClick(p,'Bereit');await p.waitForTimeout(1200);
}
(async()=>{
 const browser=await chromium.connectOverCDP('http://127.0.0.1:'+port,{timeout:15000});
 const context=browser.contexts()[0]||await browser.newContext();
 const page=await context.newPage();
 page.on('pageerror',e=>console.error('page error',String(e)));
 for(const width of [1440,390]){
  await page.setViewportSize({width,height:900});
  const pages=[['uebersicht','/17','Übersicht'],['teams','/17?tab=teams','Kurzname'],['gruppen','/17?tab=gruppen','Gruppe A'],['bracket','/18?tab=bracket','Team Nordlicht'],['admin','/admin','Teilnehmer'],['home','/','Winterpokal']];
  for(const [key,path,expect] of pages){
   if(only.length&&!only.includes(key))continue;
   try{await page.goto(base+path,{waitUntil:'domcontentloaded',timeout:20000});await settle(page,expect);await shot(page,key,width,true);}
   catch(e){console.error(key,width,String(e).slice(0,300));process.exitCode=1;}
  }
  if(only.length&&!only.includes('draft'))continue;
  try{
   await page.goto(base+'/draft',{waitUntil:'domcontentloaded'});
   await settle(page,'Draft-Raum erstellen');
   await page.getByLabel('Team 1 Name').fill(T1);
   await page.getByLabel('Team 2 Name').fill(T2);
   await shot(page,'draft-lobby',width,true);
   await page.getByRole('button',{name:/Draft-Raum erstellen/}).click();
   await page.waitForURL(/draft\/[^/]+$/,{timeout:15000});
   await page.waitForTimeout(1500);
   await shot(page,'draft-warteraum',width,true);
   await claimReady(page);
   await page.evaluate(()=>sessionStorage.clear());
   await page.reload({waitUntil:'domcontentloaded'});await page.waitForTimeout(1500);
   await claimReady(page);
   await page.waitForTimeout(3500);
   await shot(page,'draft-board',width,false);
   console.log('draft body',(await page.locator('body').innerText()).replace(/\s+/g,' ').slice(0,300));
  }catch(e){console.error('draft',width,String(e).slice(0,300));console.log((await page.locator('body').innerText().catch(()=>'')).replace(/\s+/g,' ').slice(0,600));process.exitCode=1;}
 }
 fs.writeFileSync(out+'/report.json',JSON.stringify(report,null,1));
 await page.close();process.exit(process.exitCode||0);
})().catch(e=>{console.error(e);process.exit(1)});
