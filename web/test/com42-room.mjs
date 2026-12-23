// Several computers in one room behave as one: one loudspeaker, and the microphone nearest to the talker has the word.
// A simulated room: the pages hear the same words, loud or faint; a third person can be somewhere else.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {chromium} from 'playwright';

const only = process.argv[2];
async function call(mode, check, people = 2) {
  const browser = await chromium.launch({args:['--use-fake-ui-for-media-stream','--use-fake-device-for-media-stream','--autoplay-policy=no-user-gesture-required']});
  const url = 'http://127.0.0.1:8787/join/room-'+randomUUID().slice(0,8), pages = [], errors = [];
  try {
    for (let i=0;i<people;i++) {
      const page = await (await browser.newContext({locale:'ru-RU',viewport:{width:1000,height:680}})).newPage(); pages.push(page);
      page.on('pageerror',e=>errors.push(e.message));
      await page.addInitScript(({i,mode})=>{
        localStorage.setItem('com42.voice','off'); window.Com42Android={post(){}};
        const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
        navigator.mediaDevices.getUserMedia = async wish => {
          if (!wish.audio) return real(wish);
          const ac = window.roomAudio = new AudioContext(), out = ac.createMediaStreamDestination(); await ac.resume();
          const mic = window.roomMic = ac.createGain(); mic.connect(out); window.near = mode==='same' && i ? .06 : .2;
          // Words: bursts of noise at uneven moments, the same for both pages when they share the room.
          const noise = ac.createBufferSource(), b = ac.createBuffer(1,48000,48000), d = b.getChannelData(0);
          for (let k=0;k<d.length;k++) d[k]=Math.random()*2-1;
          noise.buffer=b; noise.loop=true;
          const word = ac.createGain(); word.gain.value=0; noise.connect(word); word.connect(mic); noise.start();
          const seed = mode==='apart' && i || i===2 ? 77 : 5, talks = k => (Math.sin(k*seed*12.9898)*43758.5453%1+1)%1 > .5;
          const words = () => mode==='tone' ? 0 : i===2 ? window.far || 0 : near;
          setInterval(()=>{ word.gain.setTargetAtTime(talks(Math.floor(Date.now()/230)) ? words() : 0, ac.currentTime, .015); },20);
          if (mode==='tone') { const o=ac.createOscillator(), g=ac.createGain(); o.frequency.value=1200; g.gain.value=.3; o.connect(g); g.connect(mic); o.start(); window.tone=g; }
          const s = new MediaStream(out.stream.getAudioTracks());
          if (wish.video) (await real({video:wish.video})).getVideoTracks().forEach(t=>s.addTrack(t));
          return s;
        };
      },{i,mode});
      await page.goto(url+'?autojoin=1&name=P'+i+(i?'':'#hk='+randomUUID()));
      await page.waitForFunction(()=>joined);
    }
    await pages[0].waitForFunction(n=>latestWaiting.length===n,people-1);
    await pages[0].evaluate(()=>admitAllWaiting());
    for (const p of pages) await p.waitForFunction(n=>[...peers.values()].filter(e=>e.channel?.readyState==='open' && e.analyser).length===n,people-1);
    await check(...pages);
    assert.deepEqual(errors,[]);
  } finally { await browser.close(); }
}
const shown = p => p.evaluate(()=>!byId('roomBanner').classList.contains('hidden'));
const me = p => p.evaluate(()=>myPeerId);
const hears = p => p.evaluate(()=>Object.fromEntries([...peers].map(([id,e])=>[e.name,e.audioEl.srcObject.getAudioTracks()[0].enabled])));
const has = (p,word) => p.waitForFunction(w=>!floorShut===w && localStream.getAudioTracks()[0].enabled===w,word,{timeout:9000});
const parts = {
  same: ()=>call('same',async(a,b,c)=>{
    // Noticed by one, asked in both, answered once.
    for (const p of [a,b]) await p.waitForFunction(()=>!byId('roomBanner').classList.contains('hidden'),null,{timeout:45000});
    assert.equal(await shown(c),false);
    assert.match(await b.textContent('#roomText'),/P0/);
    await b.click('#roomYes');
    for (const p of [a,b]) await p.waitForFunction(()=>myRoom()?.members.length===2 && byId('roomBanner').classList.contains('hidden'));
    assert.equal(await c.evaluate(()=>myRoom()),null);
    // One loudspeaker: B plays the call without A, A plays nothing, C hears both.
    assert.deepEqual(await hears(b),{P0:false,P2:true}); assert.deepEqual(await hears(a),{P1:false,P2:false}); assert.deepEqual(await hears(c),{P0:true,P1:true});
    // The word goes to the nearer microphone and follows the talker; nobody is shown as muted.
    await has(a,true); await has(b,false);
    await a.evaluate(()=>{near=.05}); await b.evaluate(()=>{near=.25});
    await has(b,true); await has(a,false);
    assert.deepEqual(await c.evaluate(()=>latestPeers.map(p=>p.micMuted)),[false,false,false]);
    // C talks: the loudspeaker is at B, so A, which cannot remove that sound from its microphone, stays closed.
    await b.evaluate(()=>{near=0}); await a.evaluate(()=>{near=.2}); await has(a,true);
    await c.evaluate(()=>{window.far=.25}); await has(a,false);
    await c.evaluate(()=>{window.far=0}); await has(a,true);
    // The loudspeaker moves, headphones hear by themselves.
    await a.evaluate(()=>openRoom()); assert.equal(await a.locator('#roomSpeakers button').count(),2);
    if (process.env.COM42_SHOTS) await a.screenshot({path:process.env.COM42_SHOTS+'/room.png'});
    await a.locator('#roomSpeakers button',{hasText:'Этот компьютер'}).click();
    await b.waitForFunction(()=>myRoom().out!==myPeerId);
    assert.deepEqual([await hears(a),await hears(b)],[{P1:false,P2:true},{P0:false,P2:false}]);
    await b.evaluate(()=>toggleHeadphones()); assert.deepEqual(await hears(b),{P0:false,P2:true});
    await b.evaluate(()=>toggleHeadphones()); assert.deepEqual(await hears(b),{P0:false,P2:false});
    await a.evaluate(()=>closeSheet('roomDialog'));
    // The computer with the loudspeaker goes away: the other one must not stay silent.
    await a.evaluate(()=>executeLeave(false));
    await b.waitForFunction(()=>!myRoom() && !floorShut && byId('roomChip').hidden && [...peers.values()].every(e=>e.audioEl.srcObject.getAudioTracks()[0].enabled),null,{timeout:9000});
    console.log('Same room: one question, one loudspeaker, the word follows the talker, sound back after leaving');
  },3),
  manual: ()=>call('apart',async(a,b)=>{
    // Joined by hand, left by one click, the question is not repeated.
    await a.evaluate(()=>openRoom()); await a.locator('#roomPeople button').first().click();
    await b.waitForFunction(()=>myRoom() && !byId('roomChip').hidden);
    await b.evaluate(()=>{ wakeHud(); }); await b.click('#roomChip'); await b.click('#roomLeave');
    for (const p of [a,b]) await p.waitForFunction(()=>!myRoom() && [...peers.values()].every(e=>e.audioEl.srcObject.getAudioTracks()[0].enabled));
    await b.evaluate(()=>offerRoom([...peers.keys()][0])); assert.equal(await shown(b),false);
    // A stranger to the room cannot change it, and broken messages do nothing.
    await b.evaluate(()=>{ for (const e of peers.values()) for (const t of ['room:set:{','room:set:null','room:set:'+JSON.stringify({id:'x',n:9,members:['zz','yy'],heads:[],out:'zz',by:'q'})]) sendControl(e,t); });
    await a.waitForTimeout(300); assert.equal(await a.evaluate(()=>rooms.has('x')),false);
    console.log('Joined and left by hand');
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
