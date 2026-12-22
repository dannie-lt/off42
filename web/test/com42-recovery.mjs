// Chromium's P2P packet-loss emulator, generated audio and camera, no hardware.
// With the local relay running: node web/test/com42-recovery.mjs
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {chromium} from 'playwright';
const origin=process.argv.includes('--live')?'https://com.off42.cc':'http://127.0.0.1:8787';
const url=origin+'/join/recovery-'+randomUUID();
const browser=await chromium.launch({args:['--use-fake-device-for-media-stream','--deny-permission-prompts','--autoplay-policy=no-user-gesture-required']});
const errors=[];
async function endpoint(host) {
  const page=await browser.newPage({locale:'ru-RU',viewport:host?{width:800,height:600}:{width:360,height:740}});
  page.setDefaultTimeout(8500);
  page.on('pageerror',e=>errors.push(e.message));
  page.on('console',m=>{if(m.type()==='warning') console.log(m.text().slice(0,100))});
  // These tones are noise to the voice filter; com42-voice.mjs covers it.
  await page.addInitScript(()=>{ if (location.search.includes('autojoin=1')) window.Com42Android={post(){}}; }); // the app's bridge
  await page.addInitScript(()=>localStorage.setItem('com42.voice','off'));
  await page.addInitScript(host=>{
    const media=async ({audio,video})=>{
      const stream=new MediaStream();
      if (audio) {
        const ac=new AudioContext(), gain=ac.createGain(), out=ac.createMediaStreamDestination();
        const tone=ac.createOscillator();
        gain.gain.value=.08;
        tone.connect(gain);gain.connect(out);
        window.tone=hz=>tone.frequency.value=hz;
        window.tone(host?450:900);
        tone.start(); await ac.resume();
        stream.addTrack(out.stream.getAudioTracks()[0]);
      }
      if (video) {
        const c=document.createElement('canvas'),ctx=c.getContext('2d');
        c.width=640;c.height=360;
        setInterval(()=>{ctx.fillStyle='navy';ctx.fillRect(0,0,640,360);ctx.fillStyle='white';ctx.fillText(Date.now(),10,40)},100);
        stream.addTrack(c.captureStream(10).getVideoTracks()[0]);
      }
      return stream;
    };
    Object.defineProperty(navigator,'mediaDevices',{value:{getUserMedia:media}});
  },host);
  const session=await page.context().newCDPSession(page);
  await session.send('Network.enable');
  page.loss=loss=>session.send('Network.emulateNetworkConditionsByRule',{offline:false,
    matchedNetworkConditions:[{urlPattern:'',latency:0,uploadThroughput:-1,downloadThroughput:-1,packetLoss:loss}]});

  await page.loss(0);
  await page.goto(url+(host?'?autojoin=1&name=Host#hk='+randomUUID():'?name=Listener'));
  return page;
}
async function observe(page) {
  await page.evaluate(()=>{
    window.hz=0;
    window.events=[];
    const e=[...peers.values()][0];
    const a=e.analyser;
    a.fftSize=2048;
    a.maxDecibels=0;
    a.smoothingTimeConstant=0;
    const bins=new Uint8Array(a.frequencyBinCount);
    setInterval(()=>{
      a.getByteFrequencyData(bins);
      const peak=Math.max(...bins);
      const hz=peak>75?Math.round(bins.indexOf(peak)*a.context.sampleRate/a.fftSize/50)*50:0;
      const rate=e.micSender.getParameters().encodings[0]?.maxBitrate;
      const state=[hz,e.pressure||0,rate,!!e.recovery,!!e.recovery?.playing,!!e.hearingReplay];
      if (String(events.at(-1)?.state)!==String(state)) events.push({ms:Math.round(performance.now()),state});
      window.hz=hz;
    },40);
  });
}
const packets=page=>page.evaluate(async()=>[...(await [...peers.values()][0].pc.getStats()).values()]
  .find(s=>s.type==='inbound-rtp'&&s.kind==='audio').packetsReceived);
let a,b;
try {
  a=await endpoint(true); b=await endpoint(false);
  await a.waitForFunction(()=>joined&&amHost);
  await b.click('#lobby .btn-primary');
  await a.waitForFunction(()=>latestWaiting.length===1);
  await a.evaluate(()=>admitFirstWaiting(true));
  for(const page of [a,b]) {
    await page.waitForFunction(()=>speechGraph?.node&&[...peers.values()][0]?.heardAt);
    await observe(page);
  }
  await b.waitForFunction(()=>hz===450);
  await a.waitForFunction(()=>hz===900);
  console.log('Connected with two different generated tones');
  await a.loss(100);
  await b.waitForTimeout(260);
  const before=await packets(b);
  await a.evaluate(()=>tone(1150));
  await b.waitForTimeout(800);
  assert.equal(await packets(b),before,'outage must stop actual incoming audio packets');
  await a.evaluate(()=>tone(1650));
  await a.waitForFunction(()=>{
    const e=[...peers.values()][0];
    return e.recovery&&!e.recovery.playing&&e.micSender.getParameters().encodings[0].maxBitrate===12000&&
      !e.cameraSender.getParameters().encodings[0].active;
  });
  await a.waitForTimeout(500);
  await a.evaluate(()=>tone(650));
  assert.equal(await packets(b),before);
  assert.equal(await b.evaluate(()=>events.some(e=>[1150,1650].includes(e.state[0]))),false);
  const restored=Date.now();
  await a.loss(0);
  await b.waitForFunction(()=>hz===1150);
  await b.waitForFunction(()=>hz===1650);
  await b.waitForFunction(()=>hz===650);
  const times=await b.evaluate(()=>[1150,1650,650].map(h=>events.find(e=>e.state[0]===h)?.ms));
  console.log('Recovered tones in order at',times,'ms');
  assert(times[1]>times[0] && times[2]>times[1] && times[1]-times[0]<780);
  await a.waitForFunction(()=>![...peers.values()][0].recovery,null,{timeout:16000});
  console.log('Back to live microphone after',Date.now()-restored,'ms');
  await a.waitForFunction(()=>{
    const e=[...peers.values()][0];
    return e.micSender.track===localStream.getAudioTracks()[0] && e.cameraSender.getParameters().encodings[0].active &&
      e.micSender.getParameters().encodings[0].maxBitrate===48000;
  },null,{timeout:16000});
  await b.waitForFunction(async ()=>{
    const e=[...peers.values()][0];
    const report=[...(await e.pc.getStats()).values()].find(x=>x.type==='inbound-rtp' && x.kind==='video' && x.framesDecoded);
    return !e.hearingReplay && report?.frameWidth===640 && report.framesPerSecond>0;
  });
  console.log('Original microphone, full video and audio ceiling restored');
  await a.loss(100);
  await a.waitForTimeout(300);
  await a.evaluate(()=>tone(2100));
  await a.waitForFunction(()=>[...peers.values()][0].recovery);
  await a.evaluate(()=>toggleMic());
  // The buffer stays allocated but nothing waits in it: below, the muted tone must never be heard.
  assert(await a.evaluate(()=>!speechGraph.slots.size && ![...peers.values()][0].recovery && micMuted));
  // Packets sent just before muting are lost with the network; only the delayed speech could still arrive.
  await a.waitForTimeout(150);
  await a.loss(0);
  await b.waitForTimeout(1300);
  // Unmuting lets through the last 40 ms of live sound, so the old tone ends before that.
  await a.evaluate(()=>tone(450));
  await a.waitForTimeout(150);
  await a.evaluate(()=>toggleMic());
  await b.waitForFunction(()=>hz===450);
  assert(!await b.evaluate(()=>events.some(e=>e.state[0]===2100)));
  await a.evaluate(()=>executeLeave(true));
  assert(await a.evaluate(()=>!speechGraph && !linkTimer));
  assert.deepEqual(errors,[]);
  console.log('Mute discarded delayed speech and leaving cleared the graph');
} catch (error) {
  for (const page of [a,b]) if (page) console.log(await page.evaluate(async ()=>{
    const e=[...peers.values()][0];
    return {
      state:audioCtx?.state, worklet:!!speechGraph?.node, audioPackets:e?.inPackets,
      lastReport:e?.heardAt, channel:e?.channel?.readyState, ice:e?.pc.iceConnectionState,
      recent:window.events?.slice(-12), banner:byId('linkStatus').textContent
    };
  }));
  console.log(errors);
  throw error;
} finally {await browser.close();}
