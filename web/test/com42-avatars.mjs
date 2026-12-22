// Characters that speak for people with the camera off, and the switch between camera, avatar and black screen.
// Two real WebRTC peers with generated devices; the sound is a tone cut into syllables.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { chromium } from 'playwright';

const room = 'http://127.0.0.1:8787/join/avatars-' + randomUUID();
const browser = await chromium.launch({args:['--use-fake-device-for-media-stream','--deny-permission-prompts','--autoplay-policy=no-user-gesture-required']});
const errors = [], contexts = [];
function devices() {
  const tone = new AudioContext();
  const video = (color,w,h) => {
    const c = document.createElement('canvas'); c.width=w; c.height=h;
    const x = c.getContext('2d'), t = c.captureStream(10).getVideoTracks()[0];
    setInterval(()=>{ x.fillStyle=color; x.fillRect(0,0,w,h); x.fillStyle='#fff'; x.fillRect(Date.now()/10%w,h-12,16,4); },80);
    return t;
  };
  navigator.mediaDevices.getUserMedia = async ({video:cam,audio}) => {
    const s = new MediaStream();
    if (cam) s.addTrack(video('#223891',640,360));
    if (audio) {
      const o = tone.createOscillator(), out = tone.createMediaStreamDestination(), cut = tone.createGain(), beat = tone.createOscillator(), depth = tone.createGain();
      window.mouth = tone.createGain(); mouth.gain.value = 0;
      cut.gain.value = .5; depth.gain.value = .5; beat.frequency.value = 3;
      beat.connect(depth); depth.connect(cut.gain); o.connect(cut); cut.connect(mouth); mouth.connect(out); o.start(); beat.start(); await tone.resume();
      s.addTrack(out.stream.getAudioTracks()[0]);
    }
    return s;
  };
  navigator.mediaDevices.getDisplayMedia = async () => new MediaStream([video('#cc2222',1000,500)]);
}
async function person(index,viewport) {
  const context = await browser.newContext({locale:'ru-RU',viewport});
  contexts.push(context);
  const page = await context.newPage();
  page.setDefaultTimeout(12000);
  page.on('pageerror',e=>errors.push(e.message));
  // A tone is noise to the voice filter; com42-voice.mjs covers it.
  await page.addInitScript(()=>{ if (location.search.includes('autojoin=1')) window.Com42Android={post(){}}; }); // the app's bridge
  await page.addInitScript(()=>localStorage.setItem('com42.voice','off'));
  await page.addInitScript(devices);
  await page.goto(room + (index ? '?name=Guest' : '?autojoin=1&name=Host#hk='+randomUUID()));
  return page;
}
const shot = async (p,name) => { if (process.env.COM42_SHOTS) await p.screenshot({path:process.env.COM42_SHOTS+'/avatar-'+name+'.png'}); };
const mode = async (p,name) => {
  await p.mouse.move(200,200); await p.mouse.move(300,300);
  await p.click('#camBtn'); await p.click('#camMenu [data-cam='+name+']');
};
// What the listener sees during some seconds: mouth shapes and the way the hands travel.
const watch = (p,ms) => p.evaluate(async ms=>{
  const life = document.querySelector('.remote .live-box').life, shapes = new Set();
  let last = life.hands(), way = 0, frames = 0; const end = performance.now()+ms;
  while (performance.now()<end) {
    await new Promise(requestAnimationFrame);
    shapes.add(life.svg.querySelector('.mouth').innerHTML); frames++;
    const h = life.hands(); way += h.reduce((s,v,i)=>s+Math.abs(v-last[i]),0); last = h;
  }
  return {shapes:shapes.size,way:Math.round(way*1000/ms),frames};
},ms);
try {
  const host = await person(0,{width:1200,height:760}), guest = await person(1,{width:390,height:760});
  await host.waitForFunction(()=>joined && amHost);
  // Lobby: a character, avatar mode, and the choice survives a reload.
  await guest.click('#pickAvatar');
  assert.equal(await guest.locator('#avatarGrid button').count(),27);
  await shot(guest,'picker');
  await guest.click('#avatarGrid [data-kind=cuke]');
  await guest.click('#applyAvatar');
  await guest.click('#preMode [data-mode=live]');
  await guest.reload();
  assert.equal(await guest.evaluate(()=>byId('lobbyAvatar').life.kind),'cuke');
  assert.equal(await guest.getAttribute('#preMode [aria-checked=true]','data-mode'),'camera');
  await guest.click('#preMode [data-mode=live]');
  await shot(guest,'lobby');
  await guest.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1);
  await host.evaluate(()=>admitFirstWaiting(true));
  await host.waitForSelector('.remote.cam-off.live-avatar .live-box svg');
  assert.equal(await host.evaluate(()=>document.querySelector('.remote .live-box').life.kind),'cuke');
  assert.equal(await host.locator('.remote .cam-pill').isVisible(),true);
  assert.equal(await host.locator('.remote .avatar-circle').isVisible(),false);
  console.log('Lobby choice and avatar on entry passed');

  await guest.waitForFunction(()=>rawMic?.readyState==='live');
  const silent = await watch(host,1500);
  await guest.evaluate(()=>mouth.gain.value=.12);
  await host.waitForTimeout(3500);
  const calm = await watch(host,4000);
  assert.equal(await host.evaluate(()=>[...peers.values()][0].force||0),0);
  await guest.evaluate(()=>mouth.gain.value=.6);
  await host.waitForFunction(()=>[...peers.values()][0].force>=3);
  await host.waitForTimeout(400);
  const loud = await watch(host,4000);
  await shot(host,'loud');
  assert.deepEqual(await host.evaluate(()=>{const l=document.querySelector('.remote .label');return [stageRoot.classList.contains('hud-idle'),getComputedStyle(l).opacity,l.querySelector('.cam-pill').getClientRects().length]}),[true,'1',1]);
  console.log({silent,calm,loud});
  assert.ok(silent.shapes<=2 && calm.shapes>15 && loud.shapes>15);
  assert.ok(loud.way>calm.way*3,'a raised voice moves the hands much more');
  await guest.evaluate(()=>toggleMic());
  await host.waitForFunction(()=>[...peers.values()][0].tileEl.classList.contains('is-muted'));
  await host.waitForTimeout(500);
  assert.ok((await watch(host,700)).shapes<=2);
  await guest.evaluate(()=>toggleMic());
  console.log('Mouth, calm speech, raised voice and mute passed');

  // Recording draws the character, not a letter.
  const drawn = await host.evaluate(async()=>{
    const c = document.createElement('canvas'); c.width=1280; c.height=720;
    const r = {ctx:c.getContext('2d',{willReadFrequently:true}),members:[...peers.values()],nodes:new Map(),mix:audioCtx.createGain()};
    paintRecording(r); await new Promise(f=>setTimeout(f,500)); paintRecording(r);
    for (const n of r.nodes.values()) n.disconnect();
    const d = r.ctx.getImageData(640,0,640,720).data; let green = 0;
    for (let i=0;i<d.length;i+=4) if (d[i+1]>d[i]+40 && d[i+1]>d[i+2]+40) green++;
    return green;
  });
  assert.ok(drawn>8000,'the cucumber is in the recording: '+drawn);

  await mode(guest,'black');
  await host.waitForFunction(()=>!document.querySelector('.remote').classList.contains('live-avatar'));
  const icon = await host.locator('.remote .avatar-circle').boundingBox();
  assert.ok(icon.width>=40 && icon.width<=160 && await host.locator('.remote .avatar-circle svg').isVisible());
  assert.equal(await host.locator('.remote .live-box').isVisible(),false);
  await shot(host,'black');
  await mode(guest,'camera');
  await host.waitForFunction(()=>{const t=document.querySelector('.remote');return !t.classList.contains('cam-off') && t.querySelector('video').videoWidth===640});
  await guest.mouse.move(100,100); await guest.mouse.move(200,200);
  await guest.click('#camBtn');
  const menu = await guest.locator('#camMenu').boundingBox();
  assert.ok(menu.x>=0 && menu.x+menu.width<=390 && menu.y>=0,'menu stays on a phone screen');
  await shot(guest,'menu');
  await guest.keyboard.press('Escape');
  assert.equal(await guest.locator('#camMenu').isVisible(),false);
  await mode(guest,'live');
  await host.waitForSelector('.remote.live-avatar');
  console.log('Camera, avatar, black screen, menu and recording passed');

  // Changed during the call, and shown in the small window beside a shared screen.
  await guest.evaluate(()=>openAvatar());
  await guest.click('#avatarGrid [data-kind=toast]');
  await guest.click('#applyAvatar');
  await host.waitForFunction(()=>document.querySelector('.remote .live-box').life.kind==='toast');
  await guest.evaluate(()=>startScreenShare('window'));
  await host.waitForFunction(()=>!presentation.hidden);
  await host.evaluate(()=>setView('talk'));
  await host.waitForFunction(()=>byId('speakerFace').life?.kind==='toast' && byId('speakerFace').classList.contains('live'));
  await host.waitForTimeout(400);
  await shot(host,'share');
  await host.evaluate(()=>executeLeave(true));
  await guest.waitForFunction(()=>!joined);
  assert.equal(await host.evaluate(()=>forceMeter),null);
  assert.deepEqual(errors,[]);
  console.log('Change during the call, screen sharing and leaving passed');
} catch (error) { for (const [i,c] of contexts.entries()) await shot(c.pages()[0],'fail-'+i).catch(()=>{}); console.log(errors, await contexts[0].pages()[0].evaluate(()=>[presentation.hidden,byId('speakerPreview').hidden,byId('speakerPreview').dataset.tile,byId('speakerFace').className,byId('speakerFace').innerHTML.slice(0,200),byId('speakerFace').life?.kind])); throw error; }
finally { await browser.close(); }
