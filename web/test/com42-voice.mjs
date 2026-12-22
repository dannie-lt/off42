// Clean voice in a real WebRTC call: speech and typing generated here go in as the microphone,
// levels are measured on the other side. Needs macOS `say` and ffmpeg for the speech sample.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium } from 'playwright';

const dir = mkdtempSync(join(tmpdir(),'com42-voice-'));
execFileSync('say',['-o',dir+'/v.aiff','Good morning. Today we look at the budget, the delivery dates and the open questions. Please tell me if you cannot hear me well, and I will repeat the last part.']);
execFileSync('ffmpeg',['-v','error','-i',dir+'/v.aiff','-af','silenceremove=stop_periods=-1:stop_duration=0.15:stop_threshold=-45dB','-ar','48000','-ac','1','-f','f32le',dir+'/v.f32']);
const speech = readFileSync(dir+'/v.f32').toString('base64');
rmSync(dir,{recursive:true});

const room = 'http://127.0.0.1:8787/join/voice-' + randomUUID();
const browser = await chromium.launch({args:['--use-fake-device-for-media-stream','--deny-permission-prompts','--autoplay-policy=no-user-gesture-required']});
const errors = [];
async function person(url, sample) {
  const page = await (await browser.newContext({locale:'ru-RU',viewport:{width:900,height:640}})).newPage();
  page.setDefaultTimeout(15000);
  page.on('pageerror',e=>errors.push(e.message));
  await page.addInitScript(()=>{ if (location.search.includes('autojoin=1')) window.Com42Android={post(){}}; }); // the app's bridge
  await page.addInitScript(sample=>{
    const ac = new AudioContext({sampleRate:48000});
    window.mics = [];
    navigator.mediaDevices.getUserMedia = async ({audio}) => {
      const s = new MediaStream(); if (!audio) return s;
      const out = ac.createMediaStreamDestination();
      if (sample) {
        const pcm = new Float32Array(Uint8Array.from(atob(sample),c=>c.charCodeAt(0)).buffer);
        const peak = pcm.reduce((a,b)=>Math.max(a,Math.abs(b)),0);
        const play = (data,name) => {
          const buf = ac.createBuffer(1,data.length,48000); buf.copyToChannel(data,0);
          const src = ac.createBufferSource(), g = window[name] = ac.createGain();
          src.buffer = buf; src.loop = true; g.gain.value = 0; src.connect(g); g.connect(out); src.start();
        };
        play(pcm.map(x=>x/peak*.4),'talk');
        const keys = new Float32Array(48000*2);
        for (let at=2000,n=0; at<keys.length-6000; at+=6200+n++%5*1500) for (let i=0;i<3000;i++)
          keys[at+i] += .2*Math.exp(-i/210)*(Math.random()*1.2-.6+.4*Math.sin(i*.25)+.4*Math.sin(i*.45));
        play(keys,'typing');
      }
      await ac.resume();
      s.addTrack(out.stream.getAudioTracks()[0]); window.mics.push(out.stream.getAudioTracks()[0]);
      return s;
    };
    // Received loudness in dB over a time, from the decoded track.
    window.level = async ms => {
      const an = [...peers.values()][0].analyser, b = new Float32Array(an.fftSize = 2048);
      let sum = 0, n = 0;
      for (const end = performance.now()+ms; performance.now()<end; await new Promise(r=>setTimeout(r,30))) {
        an.getFloatTimeDomainData(b); for (const x of b) sum += x*x; n += b.length;
      }
      return 10*Math.log10(sum/n+1e-12);
    };
  },sample);
  await page.goto(room+url);
  return page;
}
const near = (a,b,d,text) => assert(Math.abs(a-b)<=d,text+' '+a.toFixed(1)+' / '+b.toFixed(1));
try {
  const host = await person('?autojoin=1&name=Host#hk='+randomUUID(),speech);
  await host.waitForFunction(()=>joined && amHost);
  const guest = await person('?name=Guest','');
  await guest.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1);
  await host.evaluate(()=>admitFirstWaiting(true));
  await guest.waitForFunction(()=>[...peers.values()][0]?.analyser);
  const sends = kind => host.waitForFunction(kind=>[...peers.values()][0]?.micSender?.track===(kind==='voice'?voice?.track:rawMic) && rawMic===mics.at(-1),kind);
  const mix = (talkGain,keys) => host.evaluate(([a,b])=>{talk.gain.value=a;typing.gain.value=b},[talkGain,keys]);
  await sends('voice');
  assert(await host.evaluate(()=>!voice.light && voice.clean));

  // Loud and quiet microphones arrive alike.
  await mix(2,0); await guest.waitForTimeout(5000);
  const loud = await guest.evaluate(()=>level(3500));
  await mix(.25,0); await guest.waitForTimeout(6000);
  const quiet = await guest.evaluate(()=>level(3500));
  console.log('Speech received, 18 dB apart at the microphone:',loud.toFixed(1),quiet.toFixed(1),'dB');
  near(loud,quiet,4,'levelled speech'); assert(loud>-30 && loud<-14);
  // The chain raises a quiet voice, so typing is judged against the voice, not by itself.
  await mix(0,1); await guest.waitForTimeout(1500);
  const cleaned = quiet - await guest.evaluate(()=>level(3000));
  await host.evaluate(()=>{openTools();byId('voiceToggle').click()});
  await sends('raw'); assert.equal(await host.evaluate(()=>localStorage.getItem('com42.voice')),'off');
  await guest.waitForTimeout(700);
  const keys = await guest.evaluate(()=>level(3000));
  await mix(.25,0); await guest.waitForTimeout(900);
  const plain = await guest.evaluate(()=>level(3500)) - keys;
  console.log('Voice above typing, plain and cleaned:',plain.toFixed(1),cleaned.toFixed(1),'dB');
  assert(cleaned-plain>6);

  await host.evaluate(()=>toggleVoice()); await sends('voice'); await mix(1,0);
  // Mute closes both the sent track and the device track.
  await host.evaluate(()=>toggleMic()); await guest.waitForTimeout(900);
  assert(await host.evaluate(()=>!voice.track.enabled && !rawMic.enabled)); assert(await guest.evaluate(()=>level(700))<-70);
  await host.evaluate(()=>toggleMic()); await guest.waitForTimeout(900);
  assert(await guest.evaluate(()=>level(1500))>-40);
  // RNNoise stops: the rest of the chain goes on. The clock stops: the plain microphone takes over and gives back.
  await host.evaluate(()=>voice.clean.port.postMessage('destroy'));
  await host.waitForFunction(()=>voice.light); assert(await guest.evaluate(()=>level(2500))>-40); await sends('voice');
  await host.evaluate(()=>{const ac=voice.ac; ac.resume=async()=>{}; ac.suspend()});
  await sends('raw'); assert(await guest.evaluate(()=>level(2000))>-40);
  await host.evaluate(()=>{delete voice.ac.resume; voice.ac.resume()});
  await sends('voice');
  await host.evaluate(()=>{for(let i=0;i<3;i++){voice.seen=performance.now()-1000;voice.clock=voice.ac.currentTime-.5;checkVoice(voice)}});
  await sends('raw'); assert(await host.evaluate(()=>voiceBroken && !voice)); assert(await guest.evaluate(()=>level(2000))>-40);
  console.log('Mute, light mode, pause and overload keep the call audible');
  // A new microphone starts a new chain; leaving releases everything.
  await host.evaluate(()=>{mics[0].stop();mics[0].dispatchEvent(new Event('ended'))});
  await host.waitForFunction(()=>micMuted); await host.evaluate(()=>toggleMic());
  await sends('voice'); await host.evaluate(()=>{talk.gain.value=1});
  await guest.waitForTimeout(700); assert(await guest.evaluate(()=>level(2000))>-40);
  await host.evaluate(()=>{window.used=voice.ac;return executeLeave(true)});
  await host.waitForFunction(()=>!voice && !rawMic && used.state==='closed' && mics.every(t=>t.readyState==='ended'));
  assert.deepEqual(errors,[]);
  console.log('New microphone and leaving passed');
} catch (error) { console.log(errors); throw error; } finally { await browser.close(); }
