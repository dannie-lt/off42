// Drawing by touch, keys on a Russian layout, a recording kept on the disk and memory over many mutes.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {chromium} from 'playwright';

const browser = await chromium.launch({args:['--use-fake-ui-for-media-stream','--use-fake-device-for-media-stream','--autoplay-policy=no-user-gesture-required','--js-flags=--expose-gc','--enable-precise-memory-info']});
const url = 'http://127.0.0.1:8787/join/tools-'+randomUUID().slice(0,8), pages = [], errors = [];
try {
  for (const i of [0,1]) {
    const page = await (await browser.newContext({locale:'ru-RU',viewport:i?{width:390,height:780}:{width:1200,height:760},hasTouch:!!i,isMobile:!!i})).newPage(); pages.push(page);
    page.on('pageerror',e=>errors.push(e.message));
    await page.addInitScript(()=>{ localStorage.setItem('com42.voice','off'); window.Com42Android={post(){}};
      navigator.mediaDevices.getDisplayMedia = async()=>{ const c=document.createElement('canvas'); c.width=1600; c.height=900; const x=c.getContext('2d'); setInterval(()=>{x.fillStyle='#eee';x.fillRect(0,0,1600,900);x.fillStyle='#333';x.fillRect(Date.now()/9%1500,40,50,50);},90); return c.captureStream(12); }; });
    await page.goto(url+'?autojoin=1&name=P'+i+(i?'':'#hk='+randomUUID()));
    await page.waitForFunction(()=>joined);
  }
  const [host,phone] = pages;
  await host.waitForFunction(()=>latestWaiting.length);
  await host.evaluate(()=>admitFirstWaiting(true));
  for (const p of pages) await p.waitForFunction(()=>[...peers.values()][0]?.channel?.readyState==='open');

  // Letters by their place on the keyboard.
  const key = (code,key)=>host.evaluate(([code,key])=>{ document.activeElement?.blur(); window.dispatchEvent(new KeyboardEvent('keydown',{code,key,bubbles:true,cancelable:true})); return [micMuted,camOff]; },[code,key]);
  assert.deepEqual(await key('KeyM','ь'),[true,false]);
  assert.deepEqual(await key('KeyM','Ь'),[false,false]);
  assert.deepEqual(await key('KeyV','м'),[false,true]);
  await host.evaluate(()=>cameraOn());

  // Memory: the speech buffer outlives a mute.
  await host.waitForFunction(()=>speechGraph?.node,null,{timeout:15000});
  assert.equal(await host.evaluate(async()=>{ const g=speechGraph; for (let i=0;i<10;i++) { toggleMic(); await new Promise(d=>setTimeout(d,60)); } return speechGraph===g && !micMuted; }),true);

  // A finger draws one long line; it reaches the other side whole, in few requests, and is not sent over and over.
  await host.evaluate(()=>startScreenShare());
  await phone.waitForFunction(()=>presentingId && screenVideo.videoWidth);
  await phone.evaluate(()=>toggleDraw());
  await phone.waitForFunction(()=>canvas.classList.contains('drawing') && canvas.clientWidth>50);
  let requests = 0;
  phone.on('request',r=>{ if (r.url().endsWith('/annotate')) requests++; });
  const box = await phone.evaluate(()=>{ const r=canvas.getBoundingClientRect(); return [r.left,r.top,r.width,r.height]; });
  const touch = await phone.context().newCDPSession(phone), at = f=>({x:box[0]+box[2]*(.1+.8*f),y:box[1]+box[3]*(.2+.6*f)});
  await touch.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[at(0)]});
  for (let i=1;i<=60;i++) { await touch.send('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[at(i/60)]}); await phone.waitForTimeout(8); }
  await touch.send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
  await host.waitForFunction(()=>latestStrokes.length && Math.max(...latestStrokes.map(s=>s.x2))>.87);
  await phone.waitForFunction(()=>!sentStrokes.size);
  const [n,first] = await host.evaluate(()=>[latestStrokes.length,Math.min(...latestStrokes.map(s=>s.x1))]);
  assert.ok(n>=20 && first<.13,'the whole line, not cut by scrolling: '+n);
  assert.ok(requests<=n/2,requests+' requests for '+n+' pieces');
  const reply = await (await host.waitForResponse(r=>r.url().includes('/poll?'))).json();
  assert.equal(reply.strokes,undefined,'an unchanged drawing is not repeated');
  await host.evaluate(()=>clearAnnotations());
  await phone.waitForFunction(()=>latestStrokes.length===0);

  // The recording goes to the disk and opens afterwards.
  await host.evaluate(()=>requestRecording());
  await phone.waitForFunction(()=>!byId('recordDialog').classList.contains('hidden') && !byId('recordOk').hidden);
  await phone.click('#recordOk');
  await host.waitForFunction(()=>capture?.disk && capture.bytes>100000,null,{timeout:20000});
  assert.equal(await host.evaluate(()=>capture.parts.length===0 && capture.limit>256*1024*1024),true);
  await host.evaluate(()=>stopRecording());
  const movie = await host.evaluate(async()=>{ const v=document.createElement('video'); v.muted=true; v.src=recordURL; await v.play(); return [v.videoWidth,(await (await fetch(recordURL)).blob()).size]; });
  assert.ok(movie[0]===1280 && movie[1]>100000);
  assert.deepEqual(errors,[]);
  console.log('Keys, mute memory, touch drawing in',requests,'requests for',n,'pieces and a disk recording passed');
} catch (e) { console.log(errors); throw e; } finally { await browser.close(); }
