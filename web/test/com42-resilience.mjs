// Privacy of the camera and microphone, and calls that survive lost requests and a relay restart.
// node com42-resilience.mjs [devices|signals|outage|restart]   (needs the local relay on 8787; "restart" starts its own)
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {randomUUID} from 'node:crypto';
import {mkdtemp, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {chromium} from 'playwright';

const only = process.argv[2], base = 'http://127.0.0.1:8787';
const browser = await chromium.launch({args:['--use-fake-ui-for-media-stream','--use-fake-device-for-media-stream','--autoplay-policy=no-user-gesture-required']});
const wait = ms => new Promise(done=>setTimeout(done,ms));

async function open(url, app) {
  const page = await (await browser.newContext({locale:'ru-RU',viewport:{width:900,height:640}})).newPage();
  page.on('pageerror',e=>{ throw e; });
  await page.addInitScript(app=>{
    localStorage.setItem('com42.voice','off');
    if (app) window.Com42Android = {post(){}};
    window.opened = []; window.cameraDelay = 0;
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async wish => {
      if (wish.video && window.cameraDelay) await new Promise(done=>setTimeout(done,window.cameraDelay));
      const stream = await real(wish); opened.push(...stream.getTracks()); return stream;
    };
  },app);
  await page.goto(url);
  return page;
}
const live = page => page.evaluate(()=>opened.filter(t=>t.readyState==='live').map(t=>t.kind).sort());
const connected = page => page.waitForFunction(()=>peers.size===1 && [...peers.values()].every(e=>['connected','completed'].includes(e.pc.iceConnectionState) && e.pc.signalingState==='stable'),null,{timeout:30000});
const packets = page => page.evaluate(async()=>{ let n=0; for (const e of peers.values()) (await e.pc.getStats()).forEach(s=>{ if (s.type==='inbound-rtp' && s.kind==='audio') n+=s.packetsReceived; }); return n; });

async function pair(origin = base, prepare) {
  const url = origin+'/join/resilience-'+randomUUID().slice(0,8);
  const host = await open(url+'?autojoin=1&name=Host#hk='+randomUUID(),true);
  await host.waitForFunction(()=>joined && amHost && !isWaiting);
  const guest = await open(url+'?name=Guest');
  await prepare?.(host,guest);
  await guest.click('#joinBtn');
  await host.waitForFunction(()=>latestWaiting.length===1);
  await host.evaluate(()=>admitFirstWaiting(true));
  return {host,guest,url};
}

const parts = {
  async devices() {
    // A link alone never joins: the visitor sees the lobby and no device opens.
    const stranger = await open(base+'/join/resilience-'+randomUUID().slice(0,8)+'?autojoin=1&name=Victim');
    await wait(1500);
    assert.deepEqual(await stranger.evaluate(()=>[joined,joining,opened.length,byId('lobby').classList.contains('hidden'),byId('nameInput').value]),[false,false,0,false,'Victim']);
    await stranger.click('#joinBtn');
    await stranger.waitForFunction(()=>joined);

    // Push-to-talk ends when the key can no longer be heard.
    const mic = () => stranger.evaluate(()=>localStream.getAudioTracks()[0].enabled);
    for (const leave of [()=>window.dispatchEvent(new Event('blur')),
      ()=>{ Object.defineProperty(document,'hidden',{value:true,configurable:true}); document.dispatchEvent(new Event('visibilitychange')); delete document.hidden; }]) {
      await stranger.evaluate(()=>{ if (!micMuted) toggleMic(); document.activeElement?.blur(); });
      await stranger.keyboard.down('Space');
      assert.equal(await mic(),true);
      await stranger.evaluate(leave);
      assert.deepEqual([await mic(),await stranger.evaluate(()=>pttActive)],[false,false]);
      await stranger.keyboard.up('Space');
    }

    // A camera that opens late respects what was chosen meanwhile.
    const cam = f => stranger.evaluate(f);
    const settled = async (label,want) => { await wait(900); assert.deepEqual([await live(stranger),await cam(()=>[camOff,localStream?.getVideoTracks().length||0])],want,label); };
    await cam(()=>{ window.cameraDelay = 500; return cameraOff(); });
    await cam(()=>{ setCamMode('camera'); setTimeout(()=>setCamMode('black'),100); });
    await settled('black screen chosen while the camera opened',[['audio'],[true,0]]);
    await cam(()=>{ toggleCam(); setTimeout(toggleCam,100); });
    await settled('the button pressed twice',[['audio'],[true,0]]);
    await cam(()=>{ setCamMode('camera'); setTimeout(()=>setCamMode('camera'),100); });
    await settled('camera chosen twice',[['audio','video'],[false,1]]);
    await cam(()=>{ switchCamera(); setTimeout(cameraOff,100); });
    await settled('camera turned off while switching',[['audio'],[true,0]]);
    await cam(()=>{ setCamMode('camera'); setTimeout(()=>executeLeave(false),100); });
    await settled('left while the camera opened',[[],[true,0]]);
    await stranger.click('#lobby #joinBtn',{timeout:1000}).catch(()=>stranger.reload().then(()=>stranger.click('#joinBtn')));
    await stranger.waitForFunction(()=>joined);
    await cam(()=>executeLeave(false));

    // Leaving while the devices are still opening cancels the call.
    const hasty = await open(base+'/join/resilience-'+randomUUID().slice(0,8));
    await hasty.evaluate(()=>{ window.cameraDelay = 800; joinCall(); });
    await hasty.waitForFunction(()=>joining);
    await wait(300);
    await hasty.evaluate(()=>executeLeave(false));
    await wait(1200);
    assert.deepEqual([await live(hasty),await hasty.evaluate(()=>[joined,byId('lobby').classList.contains('hidden')])],[[],[false,false]]);

    // Without a network the visitor gets the lobby back, not an endless "connecting".
    await hasty.route('**/token',route=>route.abort());
    await hasty.evaluate(()=>{ window.cameraDelay = 0; });
    await hasty.click('#joinBtn');
    await hasty.waitForFunction(()=>!joining && !byId('lobby').classList.contains('hidden'),null,{timeout:12000});
    console.log('Lobby, push-to-talk, late cameras and cancelled joining passed');
  },

  async signals() {
    await Promise.all(['offer','answer','both'].map(async lost=>{
      let dropped = 0;
      const {host,guest} = await pair(base,async (host,guest)=>{
        for (const page of [host,guest]) await page.route('**/signal',async route=>{
          const type = route.request().postDataJSON().type;
          // "both": the first request of each kind never leaves, and its repeats fail as well.
          if (lost==='both' ? ['offer','answer'].includes(type) && dropped<6 : type===lost && dropped<1) { dropped++; return route.abort(); }
          return route.continue();
        });
      });
      await Promise.all([connected(host),connected(guest)]);
      assert.ok(dropped>0);
    }));
    // A poll answer lost on the way brings its signals again.
    let cut = 0;
    const {host,guest} = await pair(base,async (host,guest)=>{
      for (const page of [host,guest]) await page.route('**/poll?*',async route=>{
        const reply = await route.fetch().catch(()=>null);
        if (!reply) return route.abort().catch(()=>{});
        if (cut<2 && (await reply.json().catch(()=>({}))).signals?.length) { cut++; return route.abort(); }
        return route.fulfill({response:reply}).catch(()=>{});
      });
    });
    await Promise.all([connected(host),connected(guest)]);
    assert.equal(cut,2);
    // One side starting anew is met by the other, whichever of them makes the offers.
    for (const page of [host,guest]) {
      await wait(5200);
      for (const p of [host,guest]) await p.evaluate(()=>{ window.old = [...peers.values()][0].pc; });
      await page.evaluate(()=>removePeer([...peers.keys()][0]));
      for (const p of [host,guest]) await p.waitForFunction(()=>peers.size===1 && [...peers.values()][0].pc!==old,null,{timeout:30000});
      await Promise.all([connected(host),connected(guest)]);
      const before = [await packets(host),await packets(guest)];
      await wait(700);
      assert.ok(await packets(host)>before[0] && await packets(guest)>before[1],'sound flows after a new connection');
    }
    console.log('Lost offer, answer, poll reply and a one-sided new connection passed');
  },

  async outage() {
    const {host,guest} = await pair();
    await Promise.all([connected(host),connected(guest)]);
    for (const page of [host,guest]) await page.evaluate(()=>{ window.first = [...peers.values()][0].pc; });
    await guest.route('**/api/**',route=>route.abort());
    const start = await packets(host);
    await wait(16000);
    assert.ok(await packets(host)>start+500,'sound went on without the relay');
    assert.equal(await host.evaluate(()=>latestPeers.length),1,'the relay no longer lists the guest');
    await guest.unroute('**/api/**');
    for (const page of [host,guest]) {
      await page.waitForFunction(()=>latestPeers.length===2,null,{timeout:15000});
      assert.ok(await page.evaluate(()=>[...peers.values()][0].pc===first && first.iceConnectionState!=='closed'),'the same connection');
    }
    // Removal still works at once for someone the relay has lost.
    await guest.route('**/api/**',route=>route.abort());
    await host.waitForFunction(()=>latestPeers.length===1,null,{timeout:16000});
    await host.evaluate(async()=>{ const id=[...peers.keys()][0]; await api('moderate',{actorId:myPeerId,targetId:id,action:'kick'}); });
    await host.waitForFunction(()=>peers.size===0,null,{timeout:4000});
    await guest.unroute('**/api/**');
    await guest.waitForFunction(()=>!joined,null,{timeout:12000});
    assert.deepEqual(await live(guest),[]);
    console.log('Relay out of reach for one person: same connection, and removal still works');
  },

  async restart() {
    const dir = await mkdtemp(join(tmpdir(),'com42-relay-')), port = 8791, origin = 'http://127.0.0.1:'+port;
    const relay = async () => {
      const child = spawn('npx',['wrangler','dev','--local','--ip','127.0.0.1','--port',String(port),'--inspector-port','0','--env-file','.dev.vars.example','--persist-to',dir],
        {cwd:fileURLToPath(new URL('../../server/com42-relay',import.meta.url)),stdio:'ignore',detached:true});
      // Another part may fail first and end the process: do not leave this relay on the port.
      process.once('exit',()=>{ try { process.kill(-child.pid,'SIGTERM'); } catch {} });
      for (let i=0;i<60;i++) { if (await fetch(origin+'/api/health').then(r=>r.ok).catch(()=>false)) return child; await wait(500); }
      throw new Error('the relay did not start');
    };
    const stop = child => new Promise(done=>{ child.once('exit',done); process.kill(-child.pid,'SIGTERM'); });
    let child = await relay();
    try {
      const {host,guest,url} = await pair(origin);
      await Promise.all([connected(host),connected(guest)]);
      for (const page of [host,guest]) await page.evaluate(()=>{ window.first = [...peers.values()][0].pc; window.asked = 0; const show = showWaitingScreen; showWaitingScreen = (...a)=>{ asked++; show(...a); }; });
      const late = await open(url+'?name=Late');
      await late.click('#joinBtn');
      await host.waitForFunction(()=>latestWaiting.length===1);
      await stop(child);
      assert.equal(await fetch(origin+'/api/health').then(()=>true,()=>false),false);
      child = await relay();
      const before = [await packets(host),await packets(guest)];
      await wait(6000);
      for (const [i,page] of [host,guest].entries()) {
        assert.deepEqual(await page.evaluate(()=>[joined,isWaiting,asked,latestPeers.length,[...peers.values()][0]?.pc===first]),[true,false,0,2,true]);
        assert.ok(await packets(page)>before[i]+100);
      }
      assert.deepEqual(await host.evaluate(()=>[amHost,hostPeerId===myPeerId]),[true,true]);
      // Someone at the door asks again without a click and can be let in.
      await host.waitForFunction(()=>latestWaiting.length===1,null,{timeout:15000});
      await host.evaluate(()=>admitFirstWaiting(true));
      await late.waitForFunction(()=>joined && !isWaiting && peers.size===2,null,{timeout:15000});
      console.log('Relay restart: same connections, same host, nobody in the waiting room');
    } finally { await stop(child).catch(()=>{}); await rm(dir,{recursive:true,force:true}); }
  }
};
try { await Promise.all(Object.entries(parts).filter(([name])=>!only || name===only).map(([,run])=>run())); }
finally { await browser.close(); }
