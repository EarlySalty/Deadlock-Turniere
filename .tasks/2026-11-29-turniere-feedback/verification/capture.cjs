const {chromium}=require('/home/nathanael/Documents/claude-config/tools/sichtpruefung/node_modules/playwright-core');
(async()=>{
 const [port,app,out]=process.argv.slice(2);const base='http://127.0.0.1:'+app;
 const browser=await chromium.connectOverCDP('http://127.0.0.1:'+port,{timeout:15000});
 const context=browser.contexts()[0];
 const page=await context.newPage();
 page.on('pageerror',e=>console.error('page error',String(e)));
 for(const width of [1440,390]){
  await page.setViewportSize({width,height:900});
  for(const [key,path,expected] of [['rules','/17?tab=kodex','Allgemeine Turnierregeln'],['groups','/17?tab=gruppen','Gruppe A'],['admin','/admin','Sonntags-Turnier']]){
   try{
    await page.goto(base+'/turnier'+path,{waitUntil:'domcontentloaded',timeout:15000});
    await page.getByText(expected,{exact:true}).filter({visible:true}).first().waitFor({timeout:15000});
    if(key==='admin'&&width===390){const toggle=page.locator('button[aria-expanded="false"]').filter({hasText:'Sonntags-Turnier'});if(await toggle.count()) await toggle.first().click();}
    await page.waitForTimeout(800);
    const dimensions=await page.evaluate(()=>({width:innerWidth,scroll:document.documentElement.scrollWidth}));
    console.log(key,width,dimensions);
    await page.screenshot({path:out+'/'+key+'-'+width+'.png',timeout:15000});
    if(key!=='admin'){
      const target=key==='rules'?'Allgemeine Turnierregeln':'Gruppe A';
      await page.getByText(target,{exact:true}).first().evaluate(el=>el.scrollIntoView({block:'start'}));
      await page.waitForTimeout(400);
      await page.screenshot({path:out+'/'+key+'-detail-'+width+'.png',timeout:15000});
      console.log(key,'detail',width,(await page.locator('body').innerText()).includes(key==='rules'?'Fairplay und Rücksichtnahme':'Sieg: Team Nebel'));
    }
   }catch(e){console.error(key,width,String(e));console.log((await page.locator('body').innerText().catch(()=>'' )).slice(0,2000));process.exitCode=1;}
  }
 }
 try{
  await page.goto(base+'/turnier/admin',{waitUntil:'domcontentloaded',timeout:15000});
  await page.getByText('Sonntags-Turnier',{exact:true}).filter({visible:true}).first().waitFor({timeout:15000});
  await fetch(base+'/fixture/expire');
  await page.getByText('Deine Anmeldung ist abgelaufen. Bitte melde dich neu an.',{exact:true}).waitFor({state:'attached',timeout:15000});
  await page.waitForTimeout(800);
  await page.screenshot({path:out+'/expired-390.png'});
  console.log('expired body', (await page.locator('body').innerText()).slice(0,1500));
  const before=await (await fetch(base+'/fixture/calls')).json();
  await page.waitForTimeout(6000);
  const after=await (await fetch(base+'/fixture/calls')).json();
  if(before.admin_calls!==after.admin_calls) throw Error('admin polling continues');
  console.log('401 removed protected view; no further admin polling',before.admin_calls,after.admin_calls);
 }catch(e){console.error('expired',String(e));process.exitCode=1;}
 await page.close();await browser.close();
})().catch(e=>{console.error(e);process.exit(1)});
