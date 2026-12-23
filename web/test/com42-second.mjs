// Notes from the second call: arrivals, quiet sharing, no stray start button, files in the chat, several recorders.
// Three real WebRTC peers with generated devices.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { chromium } from 'playwright';

const room = 'http://127.0.0.1:8787/join/second-' + randomUUID();
const browser = await chromium.launch({args:['--use-fake-device-for-media-stream','--deny-permission-prompts','--autoplay-policy=no-user-gesture-required']});
const errors = [];
function devices(index) {
  const picture = (color,w,h) => {
    const c = document.createElement('canvas'); c.width=w; c.height=h;
    const x = c.getContext('2d');
    setInterval(()=>{ x.fillStyle=color; x.fillRect(0,0,w,h); x.fillStyle='#fff'; x.fillRect(Date.now()/10%w,h-12,16,4); },80);
    return c.captureStream(10).getVideoTracks()[0];
  };
  navigator.mediaDevices.getUserMedia = async ({video,audio}) => {
    const s = new MediaStream();
    if (video) s.addTrack(picture(['#223891','#6b326a','#155b59'][index],640,360));
    if (audio) { const a=new AudioContext(), o=a.createOscillator(), g=a.createGain(), d=a.createMediaStreamDestination(); g.gain.value=.05; o.connect(g); g.connect(d); o.start(); s.addTrack(d.stream.getAudioTracks()[0]); }
    return s;
  };
  navigator.mediaDevices.getDisplayMedia = async () => new MediaStream([picture('#cc2222',1000,500)]);
}
async function person(index,name) {
  const page = await (await browser.newContext({locale:'ru-RU',viewport:{width:1000,height:640},acceptDownloads:true})).newPage();
  page.setDefaultTimeout(12000);
  page.on('pageerror',e=>errors.push(e.message));
  await page.addInitScript(()=>{ if (location.search.includes('autojoin=1')) window.Com42Android={post(){}}; localStorage.setItem('com42.voice','off'); });
  await page.addInitScript(devices,index);
  await page.goto(room + (index ? '?name='+name : '?autojoin=1&name='+name+'#hk='+randomUUID()));
  return page;
}
const rest = page => page.evaluate(()=>{ hudHovering=false; stageRoot.classList.add('hud-idle'); });
const notes = page => page.evaluate(()=>[...document.querySelectorAll('#arrivals span')].map(e=>e.textContent));
const admit = async (host,page) => {
  await page.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1); await host.click('#knockBanner .allow');
};
try {
  const host = await person(0,'Анна');
  await host.waitForFunction(()=>joined && amHost);
  const boris = await person(1,'Борис'); await admit(host,boris);
  await host.waitForFunction(()=>peers.size===1);
  await host.waitForFunction(()=>document.querySelector('#arrivals span')?.textContent==='Борис — теперь в звонке');
  assert.deepEqual(await notes(boris),[],'whoever was here before is not news');

  // The counter hides with the other controls, a new person is announced to everybody all the same, even in the clean view.
  await host.waitForFunction(()=>!document.querySelector('#arrivals span'));
  const vera = await person(2,'Вера'); await vera.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1);
  await boris.evaluate(()=>cleanView());
  await host.evaluate(()=>admitGuest(latestWaiting[0].peerId,true));
  for (const p of [host,boris]) await p.waitForFunction(()=>document.querySelector('#arrivals span')?.textContent==='Вера — теперь в звонке');
  await boris.waitForTimeout(350);
  assert(await boris.isVisible('#arrivals span') && await boris.isHidden('.call-actions') && await boris.isHidden('#peopleToggleBtn'));
  await boris.evaluate(()=>wakeHud());
  await host.waitForFunction(()=>[...peers.values()].filter(e=>e.channel?.readyState==='open' && e.videoEl.videoWidth).length===2);
  await boris.waitForFunction(()=>[...peers.values()].filter(e=>e.channel?.readyState==='open').length===2);
  await vera.waitForFunction(()=>[...peers.values()].filter(e=>e.channel?.readyState==='open').length===2);
  console.log('Arrivals passed');

  // Sharing with the controls at rest leaves one small button on the presenter's page and nothing on the others'.
  await host.evaluate(()=>startScreenShare('monitor'));
  await boris.waitForFunction(()=>screenVideo.videoWidth && !presentation.hidden);
  await rest(host); await rest(boris); await host.waitForTimeout(400);
  assert(await host.isVisible('#stopShare') && await host.isHidden('#fullScreenShare') && await host.isHidden('.share-name'));
  assert((await host.locator('.share-tools').boundingBox()).height<48,'one row with one button');
  assert(await boris.isHidden('.share-tools'));
  for (const id of ['screenPreview','speakerPreview']) assert.equal(await boris.getAttribute('#'+id,'title'),null,'no label may hang over the presentation');
  await host.evaluate(()=>stageRoot.classList.add('app-menu')); await host.waitForTimeout(300);
  assert(await host.isHidden('.share-tools'),'the Mac app stops from its menu');
  await host.evaluate(()=>{ stageRoot.classList.remove('app-menu'); stopScreenShare(); });
  // A video paused by the system or by moving it on the page starts again without a button.
  await boris.evaluate(()=>[...peers.values()].forEach(e=>e.videoEl.pause()));
  await boris.waitForFunction(()=>[...peers.values()].every(e=>!e.videoEl.paused));
  console.log('Quiet sharing and running video passed');

  // Files: picture and document reach both, are saved unchanged, and the relay then has nothing left.
  await host.evaluate(()=>openSidePanel('chat'));
  const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8Dwn4EIAAAwNwP/YvN0ZAAAAABJRU5ErkJggg==','base64');
  const text = Buffer.from('<script>window.hacked=1</script> отчёт');
  assert(await host.isVisible('#attachBtn'));
  await host.setInputFiles('#chatFile',[{name:'фото.png',mimeType:'image/png',buffer:png},{name:'отчёт.html',mimeType:'text/html',buffer:text}]);
  await host.fill('#chatInput','<b>привет</b>'); await host.press('#chatInput','Enter');
  for (const p of [boris,vera]) {
    await p.evaluate(()=>openSidePanel('chat'));
    await p.waitForFunction(()=>document.querySelectorAll('.msg .file:not(:disabled)').length===2 && document.querySelector('.msg .body') && [...document.querySelectorAll('.msg .body')].some(e=>e.textContent==='<b>привет</b>'));
    await p.waitForFunction(()=>document.querySelector('img.shot')?.naturalWidth===1);
    const wait = p.waitForEvent('download');
    await p.locator('.msg .file',{hasText:'отчёт.html'}).click();
    const d = await wait;
    assert.equal(d.suggestedFilename(),'отчёт.html'); assert.deepEqual(readFileSync(await d.path()),text);
  }
  await host.waitForFunction(()=>document.querySelectorAll('.msg .file:not(:disabled)').length===2);
  const id = await host.evaluate(()=>[...chatLog.values()].find(m=>m.fileId).fileId);
  await vera.waitForFunction(async i=>(await api('file/'+i,undefined,'GET')).status===404,id);
  const big = await host.evaluate(async()=>{ await sendFiles([new File([new Uint8Array(8*1024*1024+1)],'big.bin')]); return [chatFiles.size,byId('toast').textContent]; });
  assert.equal(big[0],2); assert.match(big[1],/больше 8 МБ/);
  const wait = vera.waitForEvent('download'); await vera.click('#saveChatBtn');
  const saved = readFileSync(await (await wait).path(),'utf8');
  assert.match(saved,/Анна: <b>привет<\/b>/); assert.match(saved,/Анна: \[файл: отчёт\.html\]/);
  console.log('Files and chat download passed');

  // Recording: everyone sees who records, may record too, and withdrawing consent ends every recording.
  await host.evaluate(()=>closeSidePanel()); await vera.evaluate(()=>closeSidePanel()); await boris.evaluate(()=>closeSidePanel());
  await host.evaluate(()=>recordAction()); await host.click('#recordOk');
  await boris.waitForSelector('#recordAlso:visible'); await boris.click('#recordAlso');
  assert.equal(await host.evaluate(()=>!!capture),false,'one consent of two is not enough');
  assert.equal(await boris.evaluate(()=>!!capture),false);
  await vera.click('#recordOk');
  await host.waitForFunction(()=>capture?.started && activeRecorders().length===1);
  await boris.waitForFunction(()=>capture?.started && activeRecorders().length===1);
  await vera.waitForFunction(()=>activeRecorders().length===2);
  assert.match(await vera.textContent('#recordBadge'),/Записывает: (Анна, Борис|Борис, Анна)/);
  assert.match(await host.textContent('#recordBadge'),/вы, Борис/);
  // The number of people is written once: at their button.
  await host.evaluate(()=>wakeHud());
  assert.deepEqual(await host.evaluate(()=>[document.querySelector('.meta-right').innerText.trim().replace(/\d/g,'0'),byId('peopleBtnCount').textContent]),['00:00','3']);
  // The pointer over the button or the badge names everybody who records.
  for (const at of ['#recordBtn','#recordBadge']) {
    await vera.evaluate(()=>wakeHud()); await vera.hover(at);
    await vera.waitForFunction(()=>!byId('whoTip').hidden && /^Кто записывает: (Анна, Борис|Борис, Анна)/.test(byId('whoTip').textContent));
    if (process.env.COM42_SHOTS) await vera.screenshot({path:process.env.COM42_SHOTS+'/who'+at.slice(1)+'.png'});
  }
  await host.waitForTimeout(1500);
  // The first one stops only their own; the second goes on.
  await host.click('#recordBadge'); await host.waitForSelector('#saveRecording:visible'); await host.click('#recordCancel');
  await vera.waitForFunction(()=>activeRecorders().length===1);
  assert.equal(await boris.evaluate(()=>!!capture?.started && !capture.stopping),true);
  assert.match(await host.textContent('#recordBadge'),/Записывает: Борис/);
  // Someone who only agreed joins later without a second question, then takes the consent back.
  await vera.evaluate(()=>recordAction()); await vera.click('#recordOk');
  await host.waitForFunction(()=>activeRecorders().length===2);
  await vera.waitForTimeout(1200);
  await host.click('#recordBadge');
  for (const p of [boris,vera]) await p.waitForSelector('#saveRecording:visible');
  for (const p of [host,boris,vera]) await p.waitForFunction(()=>!capture && !recorders.size && recBadge.hidden);
  // Nobody may start without everyone's consent.
  await boris.evaluate(()=>{ for (const e of peers.values()) sendControl(e,'record:on:'+crypto.randomUUID()); });
  await host.waitForTimeout(400);
  assert.equal(await host.evaluate(()=>recorders.size),0);
  console.log('Several recorders and withdrawal passed');
  assert.deepEqual(errors,[]);
} catch (e) { console.log(errors); throw e; } finally { await browser.close(); }
