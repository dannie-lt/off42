// Speech to text: only in the app, with the speaker's name and the consent of everyone; the text is private until sent.
// The app is a stand-in here; the real model is checked by COM42 --selftest.
// With COM42_SPEECH_CLI=<program: sound file -> text> and COM42_SPEECH_WAV=<file> a real voice goes the whole way.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {readFileSync, writeFileSync, mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {chromium} from 'playwright';

const cli = process.env.COM42_SPEECH_CLI, wav = process.env.COM42_SPEECH_WAV && readFileSync(process.env.COM42_SPEECH_WAV).toString('base64');
const room = 'http://127.0.0.1:8787/join/speech-' + randomUUID();
const browser = await chromium.launch({args:['--use-fake-device-for-media-stream','--deny-permission-prompts','--autoplay-policy=no-user-gesture-required']});
const errors = [], temp = mkdtempSync(join(tmpdir(),'com42-speech-'));
function devices([index,wav]) {
  navigator.mediaDevices.getUserMedia = async ({video,audio}) => {
    const s = new MediaStream();
    if (video) { const c=document.createElement('canvas'); c.width=320; c.height=180; const x=c.getContext('2d'); setInterval(()=>{x.fillStyle=index?'#6b326a':'#223891';x.fillRect(0,0,320,180);},200); s.addTrack(c.captureStream(5).getVideoTracks()[0]); }
    if (audio) {
      const a=new AudioContext(), g=a.createGain(), d=a.createMediaStreamDestination(); g.connect(d); g.gain.value=0;
      if (index && wav) { const sound=await a.decodeAudioData(Uint8Array.from(atob(wav),c=>c.charCodeAt(0)).buffer); window.talk=()=>{ const b=a.createBufferSource(); b.buffer=sound; b.connect(g); g.gain.value=1; b.start(); }; }
      else { const o=a.createOscillator(); o.frequency.value=300; o.connect(g); o.start(); window.talk=()=>{ g.gain.setValueAtTime(.2,a.currentTime); g.gain.setValueAtTime(0,a.currentTime+1); }; }
      s.addTrack(d.stream.getAudioTracks()[0]);
    }
    return s;
  };
}
// What the Mac app offers to the page.
function app() {
  const m = window.model = {installed:false,loading:false,received:0,total:1517290464}; window.calls=[]; window.saved=[]; let n=0;
  const speech = async ({action,data}) => {
    calls.push(action);
    if (action==='fetch') { m.loading=true; m.received=m.total/2; setTimeout(()=>{m.loading=false;m.installed=true;},900); }
    if (action==='cancel') m.loading=false;
    if (action==='remove') m.installed=false;
    if (action==='text') { const raw=atob(data); let peak=0; for (let i=0;i<raw.length;i+=2) { const v=(raw.charCodeAt(i+1)<<24>>16)|raw.charCodeAt(i); peak=Math.max(peak,Math.abs(v)); } (window.gotSound||=[]).push({seconds:raw.length/32000,peak}); return window.recognize ? recognize(data) : 'фраза '+(++n); }
    return action==='start'||action==='stop' ? true : {...m};
  };
  window.webkit = {messageHandlers:{com42:{postMessage:x=>calls.push(x.type)}, com42Speech:{postMessage:speech},
    com42Files:{postMessage:async x=>{ calls.push('save'); saved.push({name:x.name,text:new TextDecoder().decode(Uint8Array.from(atob(x.data),c=>c.charCodeAt(0)))}); return x.name; }}}};
}
async function person(index,name,view={width:1000,height:680}) {
  const page = await (await browser.newContext({locale:'ru-RU',viewport:view})).newPage();
  page.setDefaultTimeout(15000); page.on('pageerror',e=>errors.push(e.message));
  await page.addInitScript(()=>localStorage.setItem('com42.voice','off'));
  if (!index) { await page.addInitScript(app); if (cli) await page.exposeFunction('recognize',data=>{ const f=join(temp,'p.s16'); writeFileSync(f,Buffer.from(data,'base64')); return execFileSync(cli,[f],{encoding:'utf8',stdio:['ignore','pipe','ignore'],timeout:60000}).trim(); }); }
  await page.addInitScript(devices,[index,wav]);
  await page.goto(room + (index ? '?name='+name : '?autojoin=1&name='+name+'#hk='+randomUUID()));
  return page;
}
try {
  const anna = await person(0,'Анна'); await anna.waitForFunction(()=>joined && amHost);
  const boris = await person(1,'Борис'); await boris.click('#lobby .btn-primary');
  await anna.waitForFunction(()=>latestWaiting.length===1); await anna.click('#knockBanner .allow');
  for (const p of [anna,boris]) await p.waitForFunction(()=>[...peers.values()][0]?.channel?.readyState==='open' && [...peers.values()][0].voiceCopy?.readyState==='live');

  // A browser has no such button. The app asks before it downloads anything.
  assert(await boris.evaluate(()=>byId('tabSpeech').hidden && byId('moreSpeech').hidden));
  await anna.evaluate(()=>openSidePanel('speech'));
  await anna.waitForFunction(()=>speech.model);
  assert.match(await anna.textContent('#speechNote'),/1,5 ГБ/);
  assert.deepEqual(await anna.evaluate(()=>calls.filter(c=>c==='fetch')),[]);
  await anna.click('#speechMain');
  await anna.waitForFunction(()=>!byId('speechProgress').hidden && byId('speechMain').textContent==='Отменить');
  await anna.click('#speechMain'); await anna.waitForFunction(()=>byId('speechProgress').hidden && !speech.on);
  await anna.click('#speechMain');
  // Nothing is written down before everyone agrees; a refusal stops the request.
  await boris.waitForSelector('#recordDialog:not(.hidden)'); assert.match(await boris.textContent('#recordText'),/^Анна хочет превратить разговор в текст/);
  assert.match(await anna.textContent('#speechBadge'),/^Ждём согласия на расшифровку · 1/);
  assert.deepEqual(await anna.evaluate(()=>[speech.on,speech.ears.size,calls.includes('start')]),[false,0,false]);
  await boris.click('#recordCancel'); await anna.waitForFunction(()=>!speech.id && byId('speechBadge').hidden && /не соглашается/.test(byId('toast').textContent));
  await anna.click('#speechMain'); await boris.click('#recordOk');
  await anna.waitForFunction(()=>speech.on && speech.ears.size===2);
  await boris.waitForFunction(()=>byId('speechBadge').textContent==='● Идёт расшифровка: Анна · Остановить');
  // An outsider's number is refused: consent belongs to the request it was given to.
  await anna.evaluate(()=>{ for (const e of peers.values()) sendControl(e,'text:on:'+crypto.randomUUID()); });
  await boris.waitForTimeout(300); assert.equal(await boris.evaluate(()=>scribes.size),1);

  // Boris says a phrase: one piece, his name, the silent Anna gives nothing.
  await anna.waitForTimeout(600); await boris.evaluate(()=>talk());
  await anna.waitForFunction(()=>speech.lines.length>=1 && !speech.waiting,null,{timeout:cli?70000:15000});
  if (cli) {
    await anna.waitForTimeout(wav ? 9000 : 0); await anna.waitForFunction(()=>!speech.waiting,null,{timeout:70000});
    console.log('Real model:', JSON.stringify(await anna.evaluate(()=>speech.lines.map(l=>l.name+': '+l.text))));
  } else {
    const [one] = await anna.evaluate(()=>gotSound); assert(one.seconds>1 && one.seconds<3 && one.peak>3000,JSON.stringify(one));
    await anna.evaluate(()=>talk()); await anna.waitForFunction(()=>speech.lines.length===2);
    assert.deepEqual(await anna.evaluate(()=>speech.lines.map(l=>[l.name,l.text])),[['Борис','фраза 1'],['Анна','фраза 2']]);
    // Whoever is muted is not written down.
    await anna.evaluate(()=>{ micMuted=true; applyLocalMediaState(); talk(); }); await anna.waitForTimeout(2300);
    assert.equal(await anna.evaluate(()=>gotSound.length),2);
  }
  if (process.env.COM42_SHOTS) await anna.screenshot({path:process.env.COM42_SHOTS+'/speech.png'});

  if (!cli) {
    await anna.evaluate(()=>{ micMuted=false; applyLocalMediaState(); });
    // A newcomer is asked too. Until the answer nobody is written down, and the others see the pause.
    const vera = await person(2,'Вера',{width:390,height:760}); await vera.click('#lobby .btn-primary');
    await anna.waitForFunction(()=>latestWaiting.length===1); await anna.click('#knockBanner .allow');
    await vera.waitForSelector('#recordDialog:not(.hidden)');
    await anna.waitForFunction(()=>speech.on && speech.ears.size===0 && /Не ответили: Вера/.test(byId('speechNote').textContent));
    await boris.waitForFunction(()=>/^Расшифровка на паузе: Анна/.test(byId('speechBadge').textContent));
    const before = await anna.evaluate(()=>gotSound.length); await boris.evaluate(()=>talk()); await vera.evaluate(()=>talk()); await anna.waitForTimeout(2500);
    assert.equal(await anna.evaluate(()=>gotSound.length),before,'nothing is heard during the pause');
    await vera.click('#recordOk'); await anna.waitForFunction(()=>speech.ears.size===3);
    await boris.waitForFunction(()=>/^● Идёт расшифровка: Анна/.test(byId('speechBadge').textContent));
    // A phone has one short badge for everything; the names and the stop button are one tap away.
    await vera.waitForFunction(()=>byId('liveBadge').textContent==='● Расшифровка');
    assert(await vera.isHidden('#speechBadge') && await vera.isHidden('#recordBadge') && await vera.evaluate(()=>byId('liveBadge').offsetWidth<innerWidth/2));
    if (process.env.COM42_SHOTS) await vera.screenshot({path:process.env.COM42_SHOTS+'/phone-badge.png'});
    // The phone has no button with people, so their number stands beside the clock and opens the list.
    await vera.evaluate(()=>wakeHud()); assert(await vera.isHidden('#peopleToggleBtn')); assert.match(await vera.innerText('.meta-right'),/^3\s+\d\d:\d\d$/);
    await vera.click('.meta-right'); assert(await vera.isVisible('.invite')); await vera.click('#chatPanel .icon-close'); await vera.evaluate(()=>wakeHud());
    await vera.click('#liveBadge'); assert.match(await vera.textContent('#liveRows'),/^Кто расшифровывает: Анна/);
    if (process.env.COM42_SHOTS) await vera.screenshot({path:process.env.COM42_SHOTS+'/phone-list.png'});
    // Anybody may stop it, for everybody.
    await vera.click('#liveRows button');
    await anna.waitForFunction(()=>!speech.on && !speech.busy && !speech.id); await anna.waitForFunction(()=>byId('speechBadge').hidden);
    await boris.waitForFunction(()=>!scribes.size && byId('speechBadge').hidden); assert.equal(await vera.evaluate(()=>scribes.size+granted.size),0);
    // Whoever leaves takes the badge away too.
    await anna.click('#speechMain'); for (const p of [boris,vera]) await p.click('#recordOk');
    await vera.waitForFunction(()=>[...scribes.values()][0]?.state==='on');
    await boris.hover('#speechBadge'); await boris.waitForFunction(()=>!byId('whoTip').hidden && byId('whoTip').textContent==='Кто расшифровывает: Анна');
    await vera.evaluate(()=>executeLeave(false)); await anna.waitForFunction(()=>peers.size===1 && speech.on && speech.ears.size===2);
  }

  // The others do not get the text until it is sent; then it is an ordinary message that anybody can download.
  assert.equal(await boris.evaluate(()=>chatInOrder().filter(m=>!m.isSystem).length),0);
  await anna.click('#speechShare');
  await boris.waitForFunction(()=>chatInOrder().some(m=>/^Расшифровка разговора\n\[\d.*\] Борис: /.test(m.body)));
  assert(await anna.evaluate(()=>byId('speechShare').disabled),'nothing new to send');
  // A long text goes in several messages, nothing is lost.
  await anna.evaluate(()=>{ speech.lines.push({name:'Борис',at:Date.now(),text:'слово '.repeat(1500)+'конец'}); showSpeech(); });
  await anna.click('#speechShare');
  await boris.waitForFunction(()=>chatInOrder().map(m=>m.body||'').join('').split('слово').length===1501 && chatInOrder().every(m=>(m.body||'').length<=4000));

  // The end of the call: unsent text is saved before the app closes the page.
  await anna.evaluate(()=>{ speech.lines.push({name:'Борис',at:Date.now(),text:'последнее'}); return executeLeave(true); });
  const end = await anna.evaluate(()=>({order:calls.slice(calls.lastIndexOf('start')).filter(c=>['stop','save','call_ended'].includes(c)),saved,on:speech.on}));
  assert.deepEqual(end.order,['stop','save','call_ended']); assert(end.saved[0].text.includes('Борис: последнее') && /расшифровка .*\.txt$/.test(end.saved[0].name)); assert.equal(end.on,false);
  assert.deepEqual(errors,[]);
  console.log('Speech: asked before the download, consent of everyone, pause for a newcomer, named phrases, private until sent, saved at the end');
} finally { rmSync(temp,{recursive:true,force:true}); await browser.close(); }
