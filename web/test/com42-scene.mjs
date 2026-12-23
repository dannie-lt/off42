// Another background behind the person: what the other participant really receives.
// The generated room has a magenta square. It may reach the other side only in plain camera mode.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { chromium } from 'playwright';

const site = 'http://127.0.0.1:8787', room = site + '/join/scene-' + randomUUID();
const browser = await chromium.launch({args:['--use-angle='+(process.platform==='darwin'?'metal':'default'),'--enable-gpu','--ignore-gpu-blocklist','--use-fake-device-for-media-stream','--deny-permission-prompts','--autoplay-policy=no-user-gesture-required']});
const errors = [], outside = [], contexts = [];
function devices() {
  navigator.mediaDevices.getUserMedia = async ({video,audio}) => {
    const s = new MediaStream();
    if (video) {
      const c = document.createElement('canvas'), x = c.getContext('2d'), img = new Image();
      c.width = 1280; c.height = 720;
      const svg = Avatars.create('max',document.createElement('div')).svg;
      svg.querySelector('rect').remove(); svg.querySelector('circle').remove();
      for (const [k,v] of [['viewBox','0 0 320 240'],['width',960],['height',720],['xmlns','http://www.w3.org/2000/svg']]) svg.setAttribute(k,v);
      img.src = 'data:image/svg+xml;charset=utf-8,'+encodeURIComponent(new XMLSerializer().serializeToString(svg)); await img.decode();
      let n = 0;
      const paint = () => { x.fillStyle='#c9b78f'; x.fillRect(0,0,1280,720); x.fillStyle='#ff00ff'; x.fillRect(60,60,160,160); x.drawImage(img,160+Math.sin(n++/20)*40,0); };
      paint(); setInterval(paint,40);
      window.cameraTrack = c.captureStream(25).getVideoTracks()[0];
      s.addTrack(cameraTrack);
    }
    if (audio) s.addTrack(new AudioContext().createMediaStreamDestination().stream.getAudioTracks()[0]);
    return s;
  };
}
async function person(index) {
  const context = await browser.newContext({locale:'ru-RU',viewport:{width:1100,height:720}});
  contexts.push(context);
  const page = await context.newPage();
  page.setDefaultTimeout(20000);
  page.on('pageerror',e=>errors.push(e.message));
  page.on('request',r=>{ if (!r.url().startsWith(site) && /^http/.test(r.url())) outside.push(r.url()); });
  await page.addInitScript(()=>{ if (location.search.includes('autojoin=1')) window.Com42Android={post(){}}; }); // the app's bridge
  await page.addInitScript(()=>localStorage.setItem('com42.voice','off'));
  await page.addInitScript(devices);
  await page.goto(room + (index ? '?name=Guest' : '?autojoin=1&audioOnly=1&name=Host#hk='+randomUUID()));
  return page;
}
const mode = async (p,name) => { await p.mouse.move(200,200); await p.mouse.move(300,300); await p.click('#camBtn'); await p.click('#camMenu [data-cam='+name+']'); };
// Colours the host receives from the guest: the square, the corner of the background and the face.
const seen = p => p.evaluate(()=>{ const v = document.querySelector('.remote video'); if (!v?.videoWidth) return null;
  const c = document.createElement('canvas'); c.width=128; c.height=72; const x = c.getContext('2d'); x.drawImage(v,0,0,128,72);
  const at = (a,b)=>[...x.getImageData(a,b,1,1).data].slice(0,3); return {square:at(14,14),corner:at(122,6),face:at(64,44)}; });
const magenta = ([r,g,b]) => r>150 && b>150 && g<110;
const until = async (p,ok,what) => { for (let i=0;i<150;i++) { const s = await seen(p); if (s && ok(s)) return s; await p.waitForTimeout(100); } throw Error(what+' '+JSON.stringify(await seen(p))); };
const near = (a,b,d=45) => a.every((v,i)=>Math.abs(v-b[i])<d);
try {
  const host = await person(0), guest = await person(1);
  await host.waitForFunction(()=>joined && amHost);
  // The watcher counts every frame with the room in it from the first moment of the call.
  await host.evaluate(()=>{ window.leaks = 0; window.looks = 0; const c = document.createElement('canvas'); c.width=64; c.height=36; const x = c.getContext('2d',{willReadFrequently:true});
    const look = () => { const v = document.querySelector('.remote:not(.cam-off) video'); if (v?.videoWidth) { x.drawImage(v,0,0,64,36); const [r,g,b] = x.getImageData(7,7,1,1).data; looks++; if (r>150&&b>150&&g<110) leaks++; } requestAnimationFrame(look); }; look(); });
  await guest.click('#preMode [data-mode=scene]');
  assert.equal(await guest.locator('#sceneDialog [data-scene]').count(),44);
  await guest.click('#sceneGrid [data-scene=evening-city]');
  await guest.click('#sceneDialog .btn-primary');
  await guest.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1);
  await host.evaluate(()=>admitFirstWaiting(true));
  await until(host,s=>s.corner[2]>s.corner[0]+50 && s.face[0]>150,'evening city');
  const headers = await guest.evaluate(async()=>{ const r = await fetch('/scene/2/scene.js'); return [r.headers.get('content-security-policy'),r.headers.get('cache-control')]; });
  assert.match(headers[0],/connect-src 'self'/); assert.match(headers[1],/immutable/);
  console.log('Background before entry, person kept',await guest.evaluate(()=>({ms:Math.round(scene.ms),width:scene.canvas.width})));

  await guest.evaluate(()=>openScenes());
  await guest.waitForFunction(()=>scenePreview.videoWidth>0 && !scenePreview.hidden);
  if (process.env.COM42_SHOTS) await guest.screenshot({path:process.env.COM42_SHOTS+'/scene-picker.png'});
  for (const [width,height] of [[1100,600],[390,700],[1100,720]]) {
    await guest.setViewportSize({width,height}); await guest.waitForTimeout(150);
    const fit = await guest.evaluate(()=>{ const box=q=>document.querySelector(q).getBoundingClientRect(), b=box('#sceneDialog .btn-primary'), c=box('#sceneDialog .card'), t=box('#sceneGrid button'), h=document.elementFromPoint(b.x+b.width/2,b.bottom-3);
      return {button:b.bottom<=c.bottom && c.bottom<=innerHeight && c.top>=0 && !!h?.closest('.btn-primary'),tile:t.height}; });
    assert.ok(fit.button && fit.tile>=80,'the picker fits '+width+'x'+height+' '+JSON.stringify(fit));
    if (process.env.COM42_SHOTS) await guest.screenshot({path:process.env.COM42_SHOTS+'/scene-'+width+'-'+height+'.png'});
  }
  await guest.click('#sceneGrid [data-scene=brick]');
  await until(host,s=>s.corner[0]>s.corner[2] && s.corner[0]<170 && s.face[0]>150,'brick wall');
  await guest.setInputFiles('#sceneFile',{name:'green.svg',mimeType:'image/svg+xml',buffer:Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="900"><rect width="1600" height="900" fill="#10c040"/></svg>')});
  await until(host,s=>near(s.corner,[16,192,64]) && near(s.square,[16,192,64]),'own picture');
  await guest.click('#sceneDialog .btn-primary');
  const frames = await guest.evaluate(()=>scene.frames); await guest.waitForTimeout(2000);
  const fps = (await guest.evaluate(()=>scene.frames)-frames)/2;
  assert.ok(fps>=12,'frames per second '+fps);
  await mode(guest,'black'); await host.waitForSelector('.remote.cam-off');
  assert.deepEqual(await guest.evaluate(()=>[scene,cameraTrack.readyState]),[null,'ended']);
  await mode(guest,'scene'); await until(host,s=>near(s.corner,[16,192,64]) && s.face[0]>150,'again after the black screen');
  assert.equal(await host.evaluate(()=>leaks),0);
  assert.ok(await host.evaluate(()=>looks)>60,'the watcher really looked');
  console.log('Change during the call, own picture and black screen passed without a frame of the room,',fps,'fps');

  await mode(guest,'camera');
  await until(host,s=>magenta(s.square),'the plain camera shows the room');
  assert.equal(await guest.evaluate(()=>cameraTrack.readyState),'live');
  await mode(guest,'scene');
  await until(host,s=>near(s.square,[16,192,64]) && s.face[0]>150,'covered again');
  await host.evaluate(()=>{ leaks = 0; });

  // The module breaks: the camera goes off, the room does not appear.
  await guest.evaluate(()=>scene.worker.dispatchEvent(new MessageEvent('message',{data:{error:'test'}})));
  await host.waitForSelector('.remote.cam-off');
  assert.deepEqual(await guest.evaluate(()=>[scene,camOff,cameraTrack.readyState]),[null,true,'ended']);
  await contexts[1].route('**/scene/1/selfie.tflite',r=>r.abort());
  await contexts[1].route('**/scene/2/scene.js',async r=>{ await new Promise(f=>setTimeout(f,1200)); r.continue(); });
  await mode(guest,'scene');
  await guest.waitForFunction(()=>!camOff); await guest.waitForFunction(()=>camOff && !scene);
  assert.equal(await host.evaluate(()=>leaks),0);
  console.log('Plain camera, a broken module and a failed download passed');

  await contexts[1].unroute('**/scene/1/selfie.tflite'); await contexts[1].unroute('**/scene/2/scene.js');
  await mode(guest,'scene'); await until(host,s=>near(s.corner,[16,192,64]) && s.face[0]>150,'after recovery');
  // A closed page comes back to the same call as it was; another call and a call left on purpose start with the camera.
  const chosen = () => guest.evaluate(()=>[document.querySelector('#preMode [aria-checked=true]').dataset.mode,lastBackdrop]);
  await guest.reload();
  assert.deepEqual(await chosen(),['scene','own']);
  await guest.goto(room+'-other?name=Guest');
  assert.deepEqual(await chosen(),['camera','own']);
  await guest.goto(room+'?name=Guest');
  await guest.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1 || peers.size===1); await host.evaluate(()=>latestWaiting.length && admitFirstWaiting(true));
  await until(host,s=>near(s.corner,[16,192,64]) && s.face[0]>150,'back in the same call');
  await mode(guest,'live'); await host.waitForSelector('.remote.live-avatar');
  await guest.reload();
  assert.equal((await chosen())[0],'live');
  await guest.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1 || peers.size===1); await host.evaluate(()=>latestWaiting.length && admitFirstWaiting(true));
  await guest.waitForFunction(()=>joined && !isWaiting && camMode()==='live');
  await guest.evaluate(()=>executeLeave(false));
  await guest.waitForFunction(()=>!joined && !scene);
  await guest.goto(room+'?name=Guest');
  assert.equal((await chosen())[0],'camera');
  await host.evaluate(()=>executeLeave(true));
  assert.deepEqual([errors,outside],[[],[]]);
  console.log('Return to the same call, a new call with the camera and no requests to other sites passed');
} catch (error) { if (process.env.COM42_SHOTS) for (const [i,c] of contexts.entries()) await c.pages()[0].screenshot({path:process.env.COM42_SHOTS+'/scene-fail-'+i+'.png'}).catch(()=>{}); console.log(errors,outside); throw error; }
finally { await browser.close(); }
