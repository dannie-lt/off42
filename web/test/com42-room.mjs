// Two computers in one room. A simulated room mixes the talker with what the loudspeakers play.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {chromium} from 'playwright';

const only = process.argv[2];
async function call(mode, check) {
  const browser = await chromium.launch({args:['--use-fake-ui-for-media-stream','--use-fake-device-for-media-stream','--autoplay-policy=no-user-gesture-required']});
  const url = 'http://127.0.0.1:8787/join/room-'+randomUUID().slice(0,8), pages = [], errors = [];
  try {
    for (const i of [0,1]) {
      const page = await (await browser.newContext({locale:'ru-RU',viewport:{width:1000,height:680}})).newPage(); pages.push(page);
      page.on('pageerror',e=>errors.push(e.message));
      await page.addInitScript(({i,mode})=>{
        localStorage.setItem('com42.voice','off'); window.Com42Android={post(){}};
        const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
        navigator.mediaDevices.getUserMedia = async wish => {
          if (!wish.audio) return real(wish);
          const ac = window.roomAudio = new AudioContext(), out = ac.createMediaStreamDestination(); await ac.resume();
          const mic = window.roomMic = ac.createGain(); mic.connect(out);
          // Words: bursts of noise at uneven moments, the same for both pages when they share the room.
          const noise = ac.createBufferSource(), b = ac.createBuffer(1,48000,48000), d = b.getChannelData(0);
          for (let k=0;k<d.length;k++) d[k]=Math.random()*2-1;
          noise.buffer=b; noise.loop=true;
          const word = ac.createGain(); word.gain.value=0; noise.connect(word); word.connect(mic); noise.start();
          const seed = mode==='apart' && i ? 77 : 5, talks = k => (Math.sin(k*seed*12.9898)*43758.5453%1+1)%1 > .5;
          const quiet = mode==='tone' ? 0 : (mode==='same' && i ? .06 : .2);
          setInterval(()=>{ word.gain.setTargetAtTime(talks(Math.floor(Date.now()/230)) ? quiet : 0, ac.currentTime, .015); },20);
          if (mode==='tone') { const o=ac.createOscillator(), g=ac.createGain(); o.frequency.value=1200; g.gain.value=.3; o.connect(g); g.connect(mic); o.start(); window.tone=g; }
          const s = new MediaStream(out.stream.getAudioTracks());
          if (wish.video) (await real({video:wish.video})).getVideoTracks().forEach(t=>s.addTrack(t));
          return s;
        };
      },{i,mode});
      await page.goto(url+'?autojoin=1&name=P'+i+(i?'':'#hk='+randomUUID()));
      await page.waitForFunction(()=>joined);
    }
    await pages[0].waitForFunction(()=>latestWaiting.length);
    await pages[0].evaluate(()=>admitFirstWaiting(true));
    for (const p of pages) await p.waitForFunction(()=>[...peers.values()][0]?.channel?.readyState==='open');
    await check(...pages);
    assert.deepEqual(errors,[]);
  } finally { await browser.close(); }
}
const shown = p => p.evaluate(()=>!byId('roomBanner').classList.contains('hidden'));
const parts = {
  same: ()=>call('same',async(a,b)=>{
    await Promise.any([a,b].map(p=>p.waitForFunction(()=>!byId('roomBanner').classList.contains('hidden'),null,{timeout:40000})));
    const here = await shown(a) ? a : b, there = here===a ? b : a;
    await here.click('#roomYes');
    assert.deepEqual(await here.evaluate(()=>[roomSilent,localStream.getAudioTracks()[0].enabled,[...peers.values()].every(e=>!e.audioEl.srcObject.getAudioTracks()[0].enabled)]),[true,false,true]);
    await there.waitForFunction(()=>latestPeers.find(p=>p.peerId!==myPeerId)?.micMuted);
    // The microphone button brings the sound back, and the question is not repeated.
    await here.evaluate(()=>toggleMic());
    assert.deepEqual(await here.evaluate(()=>[roomSilent,micMuted,localStream.getAudioTracks()[0].enabled,[...peers.values()].every(e=>e.audioEl.srcObject.getAudioTracks()[0].enabled)]),[false,false,true,true]);
    await here.waitForTimeout(9000);
    assert.equal(await shown(here),false);
    console.log('Same room: noticed, one computer silent, sound back');
  }),
  apart: ()=>call('apart',async(a,b)=>{
    await a.waitForTimeout(32000);
    assert.deepEqual([await shown(a),await shown(b)],[false,false]);
    assert.deepEqual([await a.evaluate(()=>howlUntil),await b.evaluate(()=>howlUntil)],[0,0]);
    console.log('Different rooms: no question');
  }),
  tone: ()=>call('tone',async(a,b)=>{
    await a.waitForFunction(()=>howlUntil>0 && !byId('roomBanner').classList.contains('hidden'),null,{timeout:15000});
    assert.equal(await a.evaluate(()=>[...peers.values()][0].audioEl.srcObject.getAudioTracks()[0].enabled),false);
    for (const p of [a,b]) await p.evaluate(()=>{ tone.gain.value=0; });
    await a.waitForFunction(()=>howlUntil===0 && [...peers.values()][0].audioEl.srcObject.getAudioTracks()[0].enabled,null,{timeout:6000});
    console.log('Howl: loop cut for a moment, sound back');
  })
};
await Promise.all(Object.entries(parts).filter(([n])=>!only||n===only).map(([,f])=>f()));
