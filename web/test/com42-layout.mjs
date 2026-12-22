// Views of a call, controls that stay out of the way, common drawing and return after a network loss.
// Three real WebRTC peers with generated devices; more people are represented by tiles only.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { chromium } from 'playwright';

const room = 'http://127.0.0.1:8787/join/layout-' + randomUUID();
const browser = await chromium.launch({args:['--use-fake-device-for-media-stream','--deny-permission-prompts','--autoplay-policy=no-user-gesture-required']});
const errors = [], contexts = [];
function devices(index) {
  const tone = new AudioContext();
  const video = (color,w,h) => {
    const c = document.createElement('canvas'); c.width=w; c.height=h;
    const x = c.getContext('2d'), t = c.captureStream(10).getVideoTracks()[0];
    setInterval(()=>{ x.fillStyle=color; x.fillRect(0,0,w,h); x.fillStyle='#fff'; x.fillRect(Date.now()/10%w,h-12,16,4); },80);
    return t;
  };
  navigator.mediaDevices.getUserMedia = async ({video:cam,audio}) => {
    const s = new MediaStream();
    if (cam) s.addTrack(video(['#223891','#6b326a','#155b59'][index],640,360));
    if (audio) {
      const o = tone.createOscillator(), out = tone.createMediaStreamDestination();
      window.mouth = tone.createGain(); mouth.gain.value = 0;
      o.connect(mouth); mouth.connect(out); o.start(); await tone.resume();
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
  // These tones are noise to the voice filter; com42-voice.mjs covers it.
  await page.addInitScript(()=>{ if (location.search.includes('autojoin=1')) window.Com42Android={post(){}}; }); // the app's bridge
  await page.addInitScript(()=>localStorage.setItem('com42.voice','off'));
  await page.addInitScript(devices,index);
  await page.goto(room + (index ? '?name=Guest'+index : '?autojoin=1&name=Host#hk='+randomUUID()));
  return page;
}
const id = page => page.evaluate(()=>myPeerId);
const pick = async (page,name) => { await page.evaluate(()=>wakeHud()); await page.click('#viewBtn'); await page.click('#viewMenu [data-view='+name+']'); await page.waitForTimeout(380); };
const boxes = page => page.evaluate(()=>[...document.querySelectorAll('#videoGrid .tile:not(.offstage)')].map(t=>{
  const r=t.getBoundingClientRect(); return {id:t.id,x:r.left,y:r.top,w:r.width,h:r.height,c:t.className}; }));
try {
  const host = await person(0,{width:1280,height:800});
  await host.waitForFunction(()=>joined && amHost);
  const guest = await person(1,{width:1100,height:700});
  await guest.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1); await host.click('#knockBanner .allow');
  await guest.waitForFunction(()=>[...peers.values()].some(e=>e.videoEl.videoWidth));
  const guestTile = '#tile-'+await id(guest);
  await host.waitForFunction(()=>[...peers.values()].some(e=>e.videoEl.videoWidth));

  // Two people: the other fills the window, a click on the small one swaps them.
  await host.waitForTimeout(400);
  let b = await boxes(host);
  assert.equal(b.find(t=>'#'+t.id===guestTile).w,1280);
  assert(b.find(t=>t.id==='localTile').w<200);
  await host.click('#localTile video');
  await host.waitForTimeout(400);
  assert.equal((await boxes(host)).find(t=>t.id==='localTile').w,1280);
  await host.click(guestTile+' video');
  await host.waitForTimeout(400);
  const third = await person(2,{width:390,height:760});
  await third.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1); await host.click('#knockBanner .allow');
  await host.waitForFunction(()=>peers.size===2 && [...peers.values()].every(e=>e.videoEl.videoWidth));
  const thirdTile = '#tile-'+await id(third);
  await host.waitForTimeout(500);

  // Grid: equal tiles, the incomplete row is centred.
  b = await boxes(host);
  assert.equal(b.length,3);
  assert(b.every(t=>Math.abs(t.w-b[0].w)<1 && Math.abs(t.h-b[0].h)<1));
  assert(Math.abs(b.at(-1).x+b.at(-1).w/2-640)<1);
  // A tile click enlarges, another person in the strip takes over, the large one fills the display.
  await host.click(guestTile+' video'); await host.waitForTimeout(400);
  b = await boxes(host);
  const big = b.find(t=>'#'+t.id===guestTile), strip = b.filter(t=>t!==big);
  assert(big.w>900 && strip.length===2 && strip.every(t=>t.x>=big.x+big.w && t.w<200));
  await host.click(thirdTile+' video'); await host.waitForTimeout(400);
  assert((await boxes(host)).find(t=>'#'+t.id===thirdTile).w>900);
  await host.click(thirdTile+' video'); await host.waitForTimeout(500);
  b = await boxes(host);
  const full = await host.evaluate(()=>[innerWidth,innerHeight]);
  assert.deepEqual([b.length,b[0].x,b[0].y,b[0].w,b[0].h],[1,0,0,...full]);
  assert(await host.isHidden('#hudDock') && await host.isHidden(thirdTile+' .label'));
  await host.keyboard.press('Escape');
  await host.waitForFunction(()=>!view.full && !document.fullscreenElement && document.querySelector('.grid.focused'));
  await pick(host,'grid');
  console.log('Pair, grid, large with strip and full view passed');

  // Voice moves the window of the speaker and, on request, the large place.
  await pick(host,'big'); await host.evaluate(()=>setView('follow'));
  await guest.evaluate(()=>mouth.gain.value=.6);
  await host.waitForFunction(t=>document.querySelector(t).matches('.is-focused.talking'),guestTile);
  await guest.evaluate(()=>mouth.gain.value=0);
  await third.evaluate(()=>mouth.gain.value=.6);
  await host.waitForFunction(t=>document.querySelector(t).matches('.is-focused.talking'),thirdTile);
  await third.evaluate(()=>mouth.gain.value=0);
  await host.waitForTimeout(1300);
  await pick(host,'grid');
  // Nine places at most. Someone hidden who speaks takes a seat, nobody else moves.
  const crowd = await host.evaluate(async()=>{
    const grid=byId('videoGrid');
    for (let i=0;i<20;i++) { const t=document.createElement('div'); t.id='fake-'+i; t.className='tile remote cam-off'; grid.append(t); }
    updateGridMode();
    const seen=()=>[...grid.querySelectorAll('.tile:not(.offstage)')].map(t=>t.id);
    const before=seen(), more=moreTiles.textContent;
    speakerTile=byId('fake-15'); speakerTile.spokeAt=performance.now(); layoutStage();
    const after=seen();
    grid.querySelectorAll('[id^=fake]').forEach(t=>t.remove()); speakerTile=null; updateGridMode();
    return {before,after,more};
  });
  assert.equal(crowd.before.length,8); assert.equal(crowd.more,'Ещё 15');
  assert(crowd.after.includes('fake-15') && crowd.after.filter(t=>crowd.before.includes(t)).length===7);
  console.log('Speaker following and «Ещё» passed');

  // Controls: small jitter must neither show them nor keep them on screen.
  await host.mouse.move(600,300); await host.evaluate(()=>cleanView && stageRoot.classList.add('hud-idle'));
  await host.waitForTimeout(700);
  for (let i=0;i<24;i++) { await host.mouse.move(600+i%3*4,300+i%2*5); await host.waitForTimeout(40); }
  assert(await host.evaluate(()=>stageRoot.classList.contains('hud-idle')));
  await host.mouse.move(700,360,{steps:4});
  assert(!await host.evaluate(()=>stageRoot.classList.contains('hud-idle')));

  // Shared screen: whole picture beside the strip; the controls hide with the pointer resting on it.
  await host.evaluate(()=>startScreenShare('monitor'));
  for (const p of [guest,third]) await p.waitForFunction(()=>screenVideo.videoWidth && !presentation.hidden);
  await guest.waitForTimeout(500);
  await guest.mouse.move(400,300,{steps:3});
  await guest.waitForFunction(()=>stageRoot.classList.contains('hud-idle'));
  await guest.waitForTimeout(400);
  assert(await guest.isHidden('.share-tools') && await guest.isHidden('#hudDock'));
  await guest.mouse.move(460,340,{steps:4});
  const dock = await guest.evaluate(()=>[byId('screenPreview').getBoundingClientRect().bottom,byId('hudDock').getBoundingClientRect().top]);
  assert(dock[0]<=dock[1]);
  await guest.click('#fullScreenShare'); await guest.waitForTimeout(500);
  assert(await guest.evaluate(()=>{const r=byId('screenPreview').getBoundingClientRect();return r.width===innerWidth && r.height===innerHeight}));
  assert(await guest.isHidden('.share-tools') && await guest.isHidden('#hudDock'));
  await guest.keyboard.press('Escape');
  await guest.waitForFunction(()=>!view.full && presentation.classList.contains('expanded'));

  // Everyone draws on the same picture, in the same place in different windows, and erases any line.
  const at = (p,x,y) => p.evaluate(([x,y])=>{const r=canvas.getBoundingClientRect();return [r.left+r.width*x,r.top+r.height*y]},[x,y]);
  const draw = async (p,y) => { await p.mouse.move(...await at(p,.2,y)); await p.mouse.down(); await p.mouse.move(...await at(p,.6,y),{steps:8}); await p.mouse.up(); };
  const inked = (p,y) => p.evaluate(y=>ctx.getImageData(Math.round(canvas.width*.4),Math.round(canvas.height*y)-3,1,7).data.some(v=>v>0),y);
  await host.evaluate(()=>wakeHud()); await host.click('#drawBtn'); await draw(host,.3);
  await guest.evaluate(()=>wakeHud()); await guest.click('#drawBtn'); await draw(guest,.6);
  for (const p of [host,guest,third]) await p.waitForFunction(()=>latestStrokes.length>=16 && !sentStrokes.size);
  for (const p of [host,guest,third]) {
    assert(await inked(p,.3) && await inked(p,.6));
    assert(await p.evaluate(()=>Math.abs(canvas.getBoundingClientRect().width/canvas.getBoundingClientRect().height-2)<.03));
  }
  await guest.click('#eraserBtn'); await draw(guest,.3);
  for (const p of [host,third]) await p.waitForFunction(()=>latestStrokes.length && latestStrokes.every(s=>s.y1>.5));
  assert(!await inked(host,.3) && await inked(host,.6));
  await host.evaluate(()=>{toggleDraw();openSidePanel('people')});
  const row = host.locator('.peer-row',{hasText:'Guest1'});
  await row.getByText('Запретить рисовать').click();
  await guest.waitForFunction(()=>!drawMode && !mayDraw());
  const kept = await host.evaluate(()=>latestStrokes.length);
  await guest.evaluate(()=>clearAnnotations());
  await guest.waitForFunction(n=>latestStrokes.length===n,kept);
  assert.equal(await host.evaluate(()=>latestStrokes.length),kept);
  await row.getByText('Разрешить рисовать').click();
  await guest.waitForFunction(()=>mayDraw());
  await host.click('#drawSwitch');
  await guest.waitForFunction(()=>!mayDraw()); await third.waitForFunction(()=>!mayDraw());
  assert(await host.evaluate(()=>mayDraw()));
  await host.click('#drawSwitch'); await host.evaluate(()=>closeSidePanel());
  console.log('Steady controls, full screen share, common drawing, eraser and drawing rights passed');

  // A brief dip stays silent; lasting trouble is named. Shared text keeps its size.
  const link = await host.evaluate(()=>{
    const e=[...peers.values()][0], seen=[]; const shown=()=>!byId('linkBanner').classList.contains('hidden');
    clearInterval(linkTimer);
    e.pressure=1; showLinkState(); seen.push(shown());
    e.pressure=2; showLinkState(); seen.push(shown());
    e.troubleSince=performance.now()-LINK_TROUBLE_MS-1; showLinkState(); seen.push(shown());
    e.pressure=0; showLinkState(); seen.push(shown());
    linkTimer=null; monitorLinks();
    return {seen,screen:[0,1,2].map(p=>videoLevels[limitedVideo('slides',p,true)][0])};
  });
  assert.deepEqual(link,{seen:[false,false,true,false],screen:[1920,1920,1920]});

  // The network of one guest disappears for longer than the relay waits.
  // setOffline stops only requests: WebRTC on this computer goes on. Tell the pages that no media arrives either.
  // com42-resilience.mjs covers the other case, where media survives and the connection must stay.
  for (const context of contexts) await context.pages()[0].evaluate(()=>{ mediaFlows = () => false; });
  const old = await id(guest);
  await contexts[1].setOffline(true);
  await guest.waitForFunction(()=>relayLost && byId('linkStatus').textContent.startsWith('Нет связи'));
  await host.waitForFunction(id=>!peers.has(id),old,{timeout:20000});
  await contexts[1].setOffline(false);
  await guest.waitForFunction(old=>myPeerId!==old && !isWaiting && peers.size===2 && [...peers.values()].every(e=>e.videoEl.videoWidth) && screenVideo.videoWidth,old,{timeout:20000});
  await host.waitForFunction(()=>peers.size===2 && latestWaiting.length===0);
  assert.equal(await guest.evaluate(()=>byId('linkBanner').classList.contains('hidden')),true);
  console.log('Quiet banner, sharp screen and return after a lost network passed');
  // The presenter loses the network too: the screen comes back without a new choice of source.
  await contexts[0].setOffline(true);
  await guest.waitForFunction(()=>peers.size===1,null,{timeout:20000});
  await contexts[0].setOffline(false);
  await guest.waitForFunction(()=>peers.size===2 && !presentation.hidden && screenVideo.videoWidth===1000 && !screenVideo.paused,null,{timeout:20000});
  await host.evaluate(()=>executeLeave(true));
  for (const p of [guest,third]) await p.waitForFunction(()=>!joined);
  assert.deepEqual(errors,[]);
  console.log('Presenter returned with the same screen, end for all passed');
} catch (error) {
  if (process.env.COM42_SHOTS) for (const [i,c] of contexts.entries()) await c.pages()[0].screenshot({path:process.env.COM42_SHOTS+'/fail-'+i+'.png'}).catch(()=>{});
  for (const c of contexts) console.log(await c.pages()[0].evaluate(()=>({joined,isWaiting,relayLost,latest:latestPeers.length,waiting:latestWaiting.length,
    peers:[...peers.values()].map(e=>[e.pc.signalingState,e.pc.iceConnectionState,e.pc.connectionState,e.channel?.readyState,e.videoEl.videoWidth,e.requestedView,e.cameraView,e.tileEl.className])})).catch(()=>'closed'));
  console.log(errors); throw error;
} finally { await browser.close(); }
