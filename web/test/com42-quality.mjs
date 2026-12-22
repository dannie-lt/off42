// Picture and voice on bad networks: two people behind lossy-network.mjs. Needs the local relay on 8787.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {chromium} from 'playwright';
import {badNetwork,lossyArgs} from './lossy-network.mjs';

// sharp: least share of samples at 1280; width: least usual width; holes: most voice filled in by the player, %
const cases = [
  {name:'2 % loss',net:{loss:.02,delay:20},sharp:.9,holes:1},
  {name:'5 % loss',net:{loss:.05,delay:20},sharp:.8,holes:1.5},
  {name:'0.4 s delay',net:{delay:200},sharp:.9,holes:.5},
  {name:'20 % loss',net:{loss:.2,delay:20},width:160,holes:7},
  {name:'400 kbit/s',net:{rate:400000,delay:20},width:640,holes:1}
];
async function run({name,net:options,sharp,width,holes}) {
  const browser = await chromium.launch({args:[...lossyArgs,'--use-fake-ui-for-media-stream','--use-fake-device-for-media-stream','--autoplay-policy=no-user-gesture-required']});
  const net = badNetwork(options), url = 'http://127.0.0.1:8787/join/quality-'+randomUUID().slice(0,8), pages = [];
  try {
    for (const i of [0,1]) {
      const page = await (await browser.newContext({locale:'ru-RU',viewport:{width:1280,height:760}})).newPage(); pages.push(page);
      await net.attach(page,i);
      await page.addInitScript(()=>{ localStorage.setItem('com42.voice','off'); window.Com42Android={post(){}}; });
      await page.goto(url+'?autojoin=1&name=P'+i+(i?'':'#hk='+randomUUID()));
      await page.waitForFunction(()=>joined);
    }
    await pages[0].waitForFunction(()=>latestWaiting.length);
    await pages[0].evaluate(()=>admitFirstWaiting(true));
    for (const p of pages) await p.waitForFunction(()=>[...peers.values()][0]?.pc.connectionState==='connected',null,{timeout:25000});
    await pages[0].waitForTimeout(8000);
    const got = await pages[1].evaluate(async()=>{
      const read = async()=>{ let audio,wide=0; (await [...peers.values()][0].pc.getStats()).forEach(s=>{ if (s.type!=='inbound-rtp') return; if (s.kind==='audio') audio=s; else wide=Math.max(wide,s.frameWidth||0); }); return {audio,wide}; };
      const a = await read(), widths = [];
      for (let i=0;i<40;i++) { await new Promise(d=>setTimeout(d,500)); widths.push((await read()).wide); }
      const b = await read(), d = k=>b.audio[k]-a.audio[k];
      widths.sort((x,y)=>x-y);
      return {sharp:widths.filter(w=>w===1280).length/40,width:widths[20],holes:100*d('concealedSamples')/d('totalSamplesReceived')};
    });
    console.log(name,JSON.stringify(got),'really dropped',(100*net.dropped/net.sent).toFixed(1)+' %');
    if (sharp) assert.ok(got.sharp>=sharp,name+': sharp picture');
    if (width) assert.ok(got.width>=width,name+': picture width');
    assert.ok(got.holes<=holes,name+': voice');
  } finally { await browser.close(); net.close(); }
}
await Promise.all(cases.slice(0,3).map(run));
await Promise.all(cases.slice(3).map(run));
console.log('Bad networks passed');
