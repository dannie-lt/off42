// What a shared screen costs: a still one next to nothing, and on a weak link fewer frames, never a smaller picture.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {chromium} from 'playwright';
import {badNetwork,lossyArgs} from './lossy-network.mjs';

async function share(name, net, check) {
  const browser = await chromium.launch({args:[...lossyArgs,'--use-fake-ui-for-media-stream','--use-fake-device-for-media-stream','--autoplay-policy=no-user-gesture-required']});
  const link = badNetwork(net), url = 'http://127.0.0.1:8787/join/screen-'+randomUUID().slice(0,8), pages = [];
  try {
    for (const i of [0,1]) {
      const page = await (await browser.newContext({locale:'ru-RU',viewport:{width:1400,height:850}})).newPage(); pages.push(page);
      await link.attach(page,i);
      await page.addInitScript(()=>{
        localStorage.setItem('com42.voice','off'); window.Com42Android={post(){}}; window.scrolling=true; window.busy=false;
        navigator.mediaDevices.getDisplayMedia = async()=>{
          const c=document.createElement('canvas'); c.width=1920; c.height=1080; const x=c.getContext('2d'); let at=0;
          const lines=Array.from({length:300},(_,i)=>'Строка '+i+' · the quick brown fox '+i*7919%10007+' · съешь ещё этих булок '+i*104729%99991);
          // A system capture may repeat the same picture; the canvas does it at the full rate, the worst case.
          // Moving photos and film are the hardest thing to send.
          const film=document.createElement('canvas'); film.width=1400; film.height=900; const y=film.getContext('2d');
          for (let i=0;i<2500;i++) { y.fillStyle='hsl('+i*37%360+' 60% '+(20+i*13%60)+'%)'; y.fillRect(i*7919%1400,i*104729%900,20+i%90,20+i%70); }
          y.filter='blur(5px)'; y.drawImage(film,0,0);
          setInterval(()=>{ if (scrolling) at+=7; x.fillStyle='#fff'; x.fillRect(0,0,1920,1080); x.fillStyle='#111'; x.font='16px sans-serif';
            for (let i=0;i<55;i++) { const n=(at/20|0)+i; x.fillText(lines[n%300],20,20+i*20-at%20); x.fillText(lines[n*3%300],1000,20+i*20-at%20); }
            if (busy) { x.save(); x.translate(960,540); x.rotate(Math.sin(at/300)); x.scale(1.2+Math.sin(at/200)*.4,1.2+Math.sin(at/200)*.4); x.drawImage(film,-700,-450); x.restore(); } },50);
          return c.captureStream(20);
        };
      });
      await page.goto(url+'?autojoin=1&name=P'+i+'&audioOnly=1'+(i?'':'#hk='+randomUUID()));
      await page.waitForFunction(()=>joined);
    }
    const [host,guest] = pages;
    await host.waitForFunction(()=>latestWaiting.length); await host.evaluate(()=>admitFirstWaiting(true));
    for (const p of pages) await p.waitForFunction(()=>[...peers.values()][0]?.channel?.readyState==='open',null,{timeout:25000});
    await host.evaluate(()=>startScreenShare());
    const began = Date.now();
    await guest.waitForFunction(()=>screenVideo.videoWidth>0,null,{timeout:30000});
    console.log(name+', first picture after',((Date.now()-began)/1000).toFixed(1),'s');
    // "picture" counts only what is sent together with frames. Between them the browser checks the link: ten packets
    // every five seconds, which its statistics also put on the video's account. A check
    // may fall, whole or in part, into the same 50 ms as a frame, and a still frame is one packet: steps of three
    // packets and more are left out here and stay in the total, kbps.
    const measure = async seconds => ({...await host.evaluate(async seconds=>{
      const e=[...peers.values()][0], read=async()=>{ for (const s of (await e.screenSender.getStats()).values()) if (s.type==='outbound-rtp') return s; };
      const a=await read(), end=performance.now()+seconds*1000; let last=a, picture=0;
      while (performance.now()<end) { await new Promise(d=>setTimeout(d,50)); const n=await read(); if (n.framesSent>last.framesSent && n.packetsSent-last.packetsSent<3) picture+=n.bytesSent-last.bytesSent; last=n; }
      const frames=last.framesEncoded-a.framesEncoded;
      return {picture:+(picture*8/1000/seconds).toFixed(1),kbps:Math.round((last.bytesSent+last.headerBytesSent-a.bytesSent-a.headerBytesSent)*8/1000/seconds),
        fps:+(frames/seconds).toFixed(1),width:last.frameWidth,qp:Math.round((last.qpSum-a.qpSum)/Math.max(1,frames)),pressure:e.pressure||0};
    },seconds),seen:await guest.evaluate(()=>screenVideo.videoWidth)});
    await check(host,measure,(what,m)=>console.log(name+', '+what,JSON.stringify(m)));
  } finally { await browser.close(); link.close(); }
}
// Full size and no lowered frame rate for so long without a break.
const steady = async (host,ms,timeout) => {
  await host.evaluate(()=>{ window.fullSince=0; });
  await host.waitForFunction(ms=>{
    const e=[...peers.values()][0], full=e.screenSeen && !e.screenPace && !e.screenPause && (e.screenShrink||1)===1;
    if (!full) window.fullSince=0; else window.fullSince||=performance.now();
    return window.fullSince && performance.now()-window.fullSince>ms;
  },ms,{timeout});
};
// Alone first: three software encoders at once make the browser underestimate even a perfect link.
const part=process.argv[2];
if (part!=='weak') await share('Good link',{},async(host,measure,log)=>{
    // The start is slower while the browser learns the link; within 20 s the full rate must come and stay.
    await steady(host,7000,20000);
    const moving = await measure(6); log('scrolling',moving);
    await host.evaluate(()=>{ scrolling=false; });
    await host.waitForTimeout(6000);
    const still = await measure(10); log('still',still);
    assert.ok(moving.width===1920 && moving.fps>=12);
    assert.ok(still.width===1920 && still.picture<=3 && still.kbps<=25,'a still screen is almost free');
    await host.evaluate(()=>{ scrolling=true; });
    await host.waitForFunction(()=>![...peers.values()][0].screenStill,null,{timeout:2500});
    await host.waitForTimeout(1500);
    const again = await measure(4); log('scrolling again',again);
    assert.ok(again.fps>=12,'movement is smooth again at once');
  });
if (part!=='good') await Promise.all([
  share('400 kbit/s',{rate:400000,delay:20},async(host,measure,log)=>{
    // The full picture is too large for the start, then the text comes back at its own size.
    await host.waitForTimeout(45000);
    await steady(host,3000,80000);
    const text = await measure(6); log('scrolling text',text);
    assert.ok(text.width===1920 && text.seen===1920 && text.qp<=110,'full size and sharp');
  }),
  share('700 kbit/s',{rate:700000,delay:20},async(host,measure,log)=>{
    await steady(host,5000,40000);
    const text = await measure(5); log('scrolling text',text);
    assert.ok(text.width===1920 && text.fps>=6 && text.qp<=110,'text is sharp');
    await host.evaluate(()=>{ busy=true; });
    await host.waitForTimeout(12000);
    const weak = await measure(10); log('moving photos',weak);
    assert.ok(weak.width===1920 && weak.seen===1920,'full size');
    assert.ok(weak.fps>=.5 && weak.fps<=8,'fewer frames instead of a blurred picture');
    await host.evaluate(()=>{ busy=false; });
    await steady(host,3000,40000);
    const back = await measure(4); log('text again',back);
    assert.ok(back.width===1920 && back.qp<=110);
  })
]);
console.log('Shared screen passed');
