// Three real WebRTC peers. The camera and display sources are generated here,
// so this test never captures the operator's screen, camera or microphone.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { chromium } from 'playwright';

const live = process.argv.includes('--live');
const origin = live ? 'https://com.off42.cc' : 'http://127.0.0.1:8787';
const room = origin + '/join/share-' + randomUUID();
const browser = await chromium.launch({args:['--use-fake-device-for-media-stream', '--deny-permission-prompts', '--autoplay-policy=no-user-gesture-required']});
const errors = [];

function fixtures(index) {
  const devices = navigator.mediaDevices;
  window.displays = [];
  window.source = 0;
  const tone = new AudioContext();
  function video(label, color, width) {
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = width * 9 / 16;
    const ctx = canvas.getContext('2d');
    const track = canvas.captureStream(12).getVideoTracks()[0];
    Object.defineProperty(track,'label',{value:label});
    const timer = setInterval(()=>{
      if (track.readyState === 'ended') return clearInterval(timer);
      ctx.fillStyle = color;
      ctx.fillRect(0,0,width,canvas.height);
      ctx.font = '26px sans-serif';
      ctx.fillStyle = 'white';
      ctx.fillText(label,30,85);
      ctx.fillRect(Date.now()/10 % width, canvas.height-15,18,4);
    },65);
    return track;
  }
  devices.getUserMedia = async ({video:cam, audio})=>{
    const stream = new MediaStream();
    if (cam) stream.addTrack(video('Camera ' + index, ['#223891','#6b326a','#155b59'][index],480));
    if (audio) {
      const oscillator = tone.createOscillator();
      const output = tone.createMediaStreamDestination();
      oscillator.frequency.value = 500 + index*500;
      oscillator.connect(output);
      oscillator.start();
      await tone.resume();
      stream.addTrack(output.stream.getAudioTracks()[0]);
    }
    return stream;
  };
  devices.getDisplayMedia = async ()=>{
    if (window.source === -1) throw new DOMException('Cancelled','AbortError');
    if (window.source === -2) await new Promise(r=>window.acceptSource=r);
    const track = video(window.source ? 'Window B' : 'Monitor A',window.source ? '#199741' : '#cc2222', 800);
    window.displays.push(track);
    return new MediaStream([track]);
  };
  window.pixel = video => {
    if (!video?.videoWidth || video.paused) return [];
    const ctx = document.createElement('canvas').getContext('2d');
    ctx.drawImage(video,0,0);
    return [...ctx.getImageData(5,5,1,1).data];
  };
}

async function participant(index) {
  const page = await browser.newPage({locale:'ru-RU',viewport: index===2 ? {width:390,height:760} : {width:1050,height:650}});
  page.setDefaultTimeout(12000);
  page.on('pageerror',e=>errors.push(e.message));
  // These tones are noise to the voice filter; com42-voice.mjs covers it.
  await page.addInitScript(()=>{ if (location.search.includes('autojoin=1')) window.Com42Android={post(){}}; }); // the app's bridge
  await page.addInitScript(()=>localStorage.setItem('com42.voice','off'));
  await page.addInitScript(fixtures,index);
  await page.goto(room + (index ? '?name=Guest'+index : '?autojoin=1&name=Host#hk='+randomUUID()));
  return page;
}

async function admit(host,page) {
  await page.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1);
  await host.click('#knockBanner .allow');
  await page.waitForFunction(()=>joined && !isWaiting);
}

async function connected(page,n) {
  await page.waitForFunction(n=>peers.size===n && [...peers.values()].every(e=>
    e.channel?.readyState==='open' && e.videoEl.videoWidth && !e.audioEl.paused && !e.audioEl.muted),n);
}

async function displayed(page,source) {
  await page.waitForFunction(source=>{
    const [r,g] = pixel(document.getElementById('screenVideo'));
    return !presentation.hidden && (source ? g>115 && r<65 : r>150 && g<80);
  },source);
}

// The controls rest during a presentation; a deliberate mouse move brings them back.
async function wake(page) {
  await page.mouse.move(180,180); await page.mouse.move(300,260,{steps:3});
  await page.waitForFunction(()=>!stageRoot.classList.contains('hud-idle'));
}

async function choose(page,source) {
  await wake(page);
  await page.evaluate(source=>window.source=source,source);
  await page.click(source===0?'#scrBtn':'#changeShare');
  await page.click('#shareModal button:nth-child('+(source===0?1:2)+')');
  await page.waitForFunction(()=>!picking);
}

async function snapshot(page,name) {
  if (process.env.COM42_SHOTS) await page.screenshot({path:process.env.COM42_SHOTS+'/'+name+'.png'});
}

try {
  const host = await participant(0);
  await host.waitForFunction(()=>joined && amHost);
  const first = await participant(1);
  await admit(host,first);
  await Promise.all([host,first].map(p=>connected(p,1)));
  await wake(host);
  await host.click('#viewBtn'); await host.click('#viewMenu [data-view=whole]');
  await host.waitForFunction(()=>!!document.fullscreenElement);
  await choose(host,0);
  await Promise.all([host,first].map(p=>displayed(p,0)));
  // The strip shows the presenter's camera beside the screen; the other view keeps only the speaker's window.
  await first.waitForFunction(()=>{
    const t=document.querySelector('.tile.remote.strip:not(.offstage)'), r=t?.getBoundingClientRect(), s=byId('screenPreview').getBoundingClientRect();
    return r && r.left>=s.right && pixel(t.querySelector('video'))[2]>100 && byId('speakerPreview').hidden;
  });
  await first.evaluate(()=>wakeHud());
  await first.click('#viewBtn');
  await first.click('#viewMenu [data-view=talk]');
  await first.waitForFunction(()=>pixel(speakerVideo)[2]>100);
  await snapshot(host,'share-host');
  await snapshot(first,'share-guest');
  const second = await participant(2);
  await admit(host,second);
  const all = [host,first,second];
  await Promise.all(all.map(p=>connected(p,2)));
  await displayed(second,0);
  await snapshot(second,'share-mobile');
  console.log('Three cameras and active screen, including a late mobile join');
  await host.click('#screenPreview');
  await host.waitForFunction(()=>presentation.classList.contains('expanded'));
  await choose(host,-1);
  await Promise.all(all.map(p=>displayed(p,0)));
  assert.equal(await host.evaluate(()=>displays[0].readyState),'live');
  await choose(host,1);
  await Promise.all(all.map(p=>displayed(p,1)));
  assert.equal(await host.evaluate(()=>displays[0].readyState),'ended');
  await first.waitForFunction(()=>pixel(speakerVideo)[2]>100);
  await first.click('#speakerPreview');
  await first.waitForFunction(()=>!presentation.classList.contains('expanded'));
  await first.click('#screenPreview');
  await wake(host);
  await host.click('#hideCall');
  await host.waitForFunction(()=>!document.fullscreenElement && document.body.classList.contains('call-hidden'));
  assert.equal(await host.isVisible('#videoGrid'),false);
  assert.match(await host.title(),/Идёт показ/);
  await displayed(first,1);
  await host.keyboard.press('Escape');
  assert.equal(await host.isVisible('#presentation'),true);
  await wake(host);
  await host.click('#viewBtn'); await host.click('#viewMenu [data-view=whole]');
  await host.waitForFunction(()=>!!document.fullscreenElement);
  console.log('Full screen, cancel, source switch, camera swap and preview pixels passed');
  await wake(host);
  await host.click('#swapView');
  await choose(first,0);
  await second.waitForFunction(()=>!document.getElementById('nextScreen').hidden);
  await wake(second);
  await second.waitForSelector('#nextScreen');
  await wake(second);
  await second.click('#nextScreen');
  await displayed(second,0);
  await wake(second);
  await second.click('#nextScreen');
  await displayed(second,1);
  await first.click('#stopShare');
  await second.waitForSelector('#nextScreen',{state:'hidden'});
  console.log('Concurrent presenters, mobile screen selection and hidden browser view passed');
  await wake(host);
  await host.click('#camBtn'); await host.click('#camMenu [data-cam=black]');
  await first.waitForFunction(()=>!speakerVideo.srcObject && document.querySelector('#speakerFace .icon')?.firstChild);
  await displayed(first,1);
  await wake(host);
  await host.click('#camBtn'); await host.click('#camMenu [data-cam=camera]');
  await first.waitForFunction(()=>pixel(speakerVideo)[2]>100);
  await host.click('#stopShare');
  await Promise.all(all.map(p=>p.waitForFunction(()=>presentation.hidden && !screenVideo.srcObject)));
  await Promise.all(all.map(p=>connected(p,2)));
  const leaving = await first.evaluate(()=>myPeerId);
  await host.hover('#tile-'+leaving); await host.click('#tile-'+leaving+' .tile-expand');
  await host.waitForFunction(()=>document.querySelector('.grid.focused'));
  await choose(first,0);
  await displayed(host,0);
  // Delay the HTTP leave so removal must work before the next server update.
  await first.route('**/leave',async route=>{
    await new Promise(r=>setTimeout(r,1600));
    await route.continue();
  });
  await wake(first);
  await first.click('#hangupBtn');
  const start = Date.now();
  await first.click('#leaveButtons .btn-danger');
  await Promise.all([host,second].map(page=>page.waitForFunction(id=>
    !peers.has(id) && !document.getElementById('tile-'+id) && !document.querySelector('.grid.focused')
    && presentation.hidden && !speakerVideo.srcObject && document.getElementById('peerCount').textContent==='2',
    leaving,{timeout:1400})));
  console.log('Focused presenter removed in',Date.now()-start,'ms');
  await first.waitForFunction(()=>!joined);
  assert.equal(await first.evaluate(()=>displays.every(t=>t.readyState==='ended')),true);
  await first.waitForResponse(r => r.url().endsWith('/leave') && r.ok());
  await first.unroute('**/leave');
  await admit(host,first);
  await Promise.all(all.map(p=>connected(p,2)));
  const closed = Date.now();
  const closedPeer = await second.evaluate(()=>myPeerId);
  await second.close();
  await host.waitForFunction(id=>!document.getElementById('tile-'+id) &&
    !latestPeers.some(p=>p.peerId===id) && document.getElementById('peerCount').textContent==='2',
    closedPeer,{timeout:3000});
  console.log('Closed tab removed in',Date.now()-closed,'ms');
  await choose(host,0);
  await displayed(first,0);
  await host.evaluate(()=>{const t=screenStream.getVideoTracks()[0]; t.stop(); t.dispatchEvent(new Event('ended'))});
  await first.waitForFunction(()=>presentation.hidden);
  await choose(host,0);
  await host.evaluate(()=>{window.source=-2;startScreenShare('window')});
  await host.waitForFunction(()=>!!window.acceptSource);
  await host.click('#stopShare');
  await host.evaluate(()=>window.acceptSource());
  await host.waitForFunction(()=>!picking && !screenStream && displays.every(t=>t.readyState==='ended'));
  await wake(host);
  await host.click('#viewBtn'); await host.click('#viewMenu [data-view=whole]');
  await host.waitForFunction(()=>!document.fullscreenElement);
  await host.evaluate(()=>executeLeave(true));
  await first.waitForFunction(()=>!joined);
  assert.deepEqual(errors,[]);
  console.log('Rejoin, tab close, system stop and end-for-all passed');
} finally {
  await browser.close();
}
