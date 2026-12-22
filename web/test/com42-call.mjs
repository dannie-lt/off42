// Start the local relay with the example environment (see server/com42-relay/README.md).
// Uses only generated media. An explicit --live selects an isolated, random public meeting.
import { chromium } from 'playwright';
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';

const live = process.argv.includes('--live');
const origin = live ? 'https://com.off42.cc' : 'http://127.0.0.1:8787';
const url = origin + '/join/call-' + randomUUID().slice(0, 16);
const title = 'Обсуждение проекта и план работ на следующую неделю — команда А + Б & QA';
const titleHash = '#title=' + encodeURIComponent(title);
const browser = await chromium.launch({ args: ['--use-fake-device-for-media-stream', '--deny-permission-prompts', '--autoplay-policy=no-user-gesture-required'] });
const errors = [];

async function client(mac) {
  const page = await browser.newPage({locale:'ru-RU',viewport: mac ? {width:766,height:585} : {width:360,height:740}, isMobile: !mac, hasTouch: !mac });
  page.setDefaultTimeout(10000);
  page.on('pageerror', e => errors.push(e.message));
  // These tones are noise to the voice filter; com42-voice.mjs covers it.
  await page.addInitScript(()=>{ if (location.search.includes('autojoin=1')) window.Com42Android={post(){}}; }); // the app's bridge
  await page.addInitScript(()=>localStorage.setItem('com42.voice','off'));
  await page.addInitScript(mac => {
    window.events = [];
    if (mac) window.webkit = {messageHandlers:{com42:{postMessage: m => events.push(m)}}};
    const sources = [];
    if (location.protocol === 'https:') {
      const NativePC = window.RTCPeerConnection;
      window.RTCPeerConnection = class extends NativePC {
        constructor(config) { super({...config, iceTransportPolicy: 'relay'}); }
      };
    }
    navigator.mediaDevices.getUserMedia = async ({video, audio}) => {
      if (window.denyAudio && audio) throw new DOMException('Mic off', 'NotAllowedError');
      const stream = new MediaStream();
      if (audio) {
        const ctx = new AudioContext();
        const tone = ctx.createOscillator();
        tone.frequency.value = mac ? 750 : 1500;
        const out = ctx.createMediaStreamDestination();
        tone.connect(out);
        tone.start();
        await ctx.resume();
        sources.push(ctx);
        stream.addTrack(out.stream.getAudioTracks()[0]);
      }
      if (video) {
        const canvas = document.createElement('canvas');
        const ctx = canvas.getContext('2d');
        const timer = setInterval(() => {
          ctx.fillStyle = mac ? 'blue' : 'green';
          ctx.fillRect(0,0,300,150);
          ctx.fillText(Date.now(),10,20);
          if (!stream.active) clearInterval(timer);
        }, 70);
        stream.addTrack(canvas.captureStream(12).getVideoTracks()[0]);
      }
      return stream;
    };
    const play = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function() {
      if (window.blockPlay && this instanceof HTMLAudioElement) return Promise.reject(new DOMException('Tap', 'NotAllowedError'));
      return play.call(this);
    };
  }, mac);
  return page;
}

async function stats() {
  const entry = [...peers.values()][0];
  if (!entry) return {};
  const { pc, videoEl, audioEl = videoEl, analyser } = entry;
  let hz = 0, packets = 0, energy = 0;
  if (analyser) {
    analyser.maxDecibels = 0;
    analyser.smoothingTimeConstant = 0;
    analyser.fftSize = 2048;
    const data = new Uint8Array(analyser.frequencyBinCount);
    analyser.getByteFrequencyData(data);
    hz = data.indexOf(Math.max(...data)) * audioCtx.sampleRate / analyser.fftSize;
  }
  for (const s of (await pc.getStats()).values()) {
    if (s.type === 'inbound-rtp' && s.kind === 'audio') {
      packets = s.packetsReceived;
      energy = s.totalAudioEnergy;
    }
  }
  return {hz, packets, energy, muted:audioEl.muted, paused:audioEl.paused, t:audioEl.currentTime, video:videoEl.videoWidth};
}

async function sound(page, expected, video = true) {
  const start = await page.evaluate(stats);
  let s;
  for (let i=0; i<40; i++) {
    await page.waitForTimeout(180);
    s = await page.evaluate(stats);
    if (Math.abs(s.hz - expected) < 120 && !s.muted && !s.paused && s.t > (start.t || 0)
        && s.packets > (start.packets || 0) && s.energy > (start.energy || 0) && (!video || s.video)) {
      console.log('received', expected, 'Hz', s.packets, 'packets, video width', s.video);
      return;
    }
  }
  assert.fail(JSON.stringify({expected,start,s,errors}));
}

// The controls rest in a call; a deliberate mouse move brings them back.
async function wake(page) {
  await page.mouse.move(180,250); await page.mouse.move(280,300,{steps:3});
  await page.waitForFunction(()=>!stageRoot.classList.contains('hud-idle'));
}

async function bounds(page, selector) {
  const bad = await page.locator(selector).evaluateAll(nodes => nodes.filter(n => {
    const b = n.getBoundingClientRect();
    if (!b.width) return false;
    const parent = n.closest('.card, .stage').getBoundingClientRect();
    return b.left < parent.left || b.right > parent.right || n.scrollWidth > n.clientWidth + 1 ||
      n.scrollHeight > n.clientHeight + 1 || !n.contains(document.elementFromPoint(b.x+b.width/2,b.y+b.height/2));
  }).map(n=>n.id || n.className));
  assert.deepEqual(bad, []);
}

try {
  const host = await client(true), guest = await client(false);
  await host.goto(url + '?autojoin=1&name=Host' + titleHash + '&hk=' + randomUUID());
  await host.waitForFunction(() => joined && amHost);
  await guest.goto(url + titleHash);
  assert.equal(await guest.textContent('#lobbyRoom'),'Комната: ' + title);
  assert.equal(await host.textContent('#roomPill'),title);
  for (const width of [320,360,393,430]) {
    await guest.setViewportSize({width,height:740});
    await bounds(guest,'.pre-toggles button');
  }
  await guest.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1);
  await host.evaluate(()=>admitFirstWaiting(true));
  await guest.waitForFunction(() => joined && peers.size === 1);
  await bounds(guest,'.control-strip button, .top-pill');
  const both = () => Promise.all([sound(host,1500),sound(guest,750)]);
  await both();
  // WebKit's native play triangle inherits the video's transform on pause.
  await host.evaluate(() => document.getElementById('localVideo').pause());
  await host.waitForFunction(() => getComputedStyle(document.getElementById('localVideo')).transform === 'none');
  await sound(guest,750);
  await host.evaluate(() => document.getElementById('localVideo').play());
  await host.waitForFunction(() => new DOMMatrix(getComputedStyle(document.getElementById('localVideo')).transform).a === -1);
  if (live) {
    const route = await host.evaluate(async () => {
      const stats = await [...peers.values()][0].pc.getStats();
      const pair = [...stats.values()].find(s => s.type === 'candidate-pair' && s.nominated && s.state === 'succeeded');
      return stats.get(pair.localCandidateId).candidateType;
    });
    assert.equal(route,'relay');
    console.log('TURN relay selected');
  }
  await host.evaluate(()=>{[...peers.values()][0].com42Hidden = true});
  assert.equal((await host.evaluate(stats)).muted,true);
  await host.evaluate(()=>{[...peers.values()][0].com42Hidden = false});
  await wake(host);
  await host.click('#chatToggleBtn');
  for (const width of [721,766,890,940,1024,1440]) {
    await host.setViewportSize({width,height:585});
    await host.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));  // the layout follows in the next frame
    await bounds(host,'.control-strip button, #collapseCapsuleBtn, .top-pill, .remote .tile-expand');
  }
  await host.setViewportSize({width:766,height:585});
  await wake(host);
  await host.click('#collapseCapsuleBtn');
  assert.equal(await host.evaluate(()=>events.at(-1).type),'collapse_capsule');
  await host.setViewportSize({width:1,height:1});
  await both();
  await host.evaluate(()=>window.com42ToggleMic());
  await guest.waitForFunction(()=>[...peers.values()][0]?.tileEl.classList.contains('is-muted'));
  await guest.waitForTimeout(500);
  assert.equal((await guest.evaluate(stats)).hz,0);
  await host.evaluate(()=>window.com42ToggleMic());
  await host.setViewportSize({width:766,height:585});
  await sound(guest,750);
  await wake(guest);
  await guest.click('#camBtn'); await guest.click('#camMenu [data-cam=black]');
  await wake(host);
  await host.click('#camBtn'); await host.click('#camMenu [data-cam=black]');
  await guest.waitForFunction(()=>isAcousticMode());
  await Promise.all([sound(host,1500,false),sound(guest,750,false)]);
  await wake(host);
  await host.click('#camBtn'); await host.click('#camMenu [data-cam=camera]');
  await wake(guest);
  await guest.click('#camBtn'); await guest.click('#camMenu [data-cam=camera]');
  await both();
  await guest.evaluate(()=>executeLeave(false));
  await host.waitForFunction(()=>peers.size===0);
  await guest.reload();
  assert.equal(await guest.textContent('#lobbyRoom'),'Комната: ' + title);
  await guest.evaluate(()=>{window.blockPlay=true; window.denyAudio=true});
  await guest.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1);
  await host.evaluate(()=>admitFirstWaiting(true));
  await guest.waitForSelector('#audioUnlockBanner:not(.hidden)');
  await guest.click('#audioUnlockBanner button');
  await guest.waitForSelector('#audioUnlockBanner:not(.hidden)');
  await guest.evaluate(()=>{window.blockPlay=false; window.denyAudio=false});
  await guest.click('#audioUnlockBanner button');
  await sound(guest,750);
  await wake(guest);
  await guest.click('#micBtn');
  await sound(host,1500,false);
  assert.deepEqual(errors,[]);
  await host.evaluate(()=>executeLeave(true));
  await guest.waitForFunction(()=>!joined);
  console.log('call ended on both clients');
} finally {
  await browser.close();
}
