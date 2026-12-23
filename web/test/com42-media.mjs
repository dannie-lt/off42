// Local relay by default. The display, cameras and microphones below are synthetic.
// Run with node web/test/com42-media.mjs. FFmpeg decodes the downloaded recording.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {chromium} from 'playwright';
const browser=await chromium.launch({args:['--use-fake-device-for-media-stream', '--deny-permission-prompts', '--autoplay-policy=no-user-gesture-required']});
const origin=process.argv.includes('--live')?'https://com.off42.cc':'http://127.0.0.1:8787';
const url=origin+'/join/media-'+randomUUID();
const errors=[];
function fixtures(index) {
  function video(color,width) {
    const canvas=document.createElement('canvas');
    canvas.width=width;canvas.height=width*9/16;
    const ctx=canvas.getContext('2d');
    const track=canvas.captureStream(24).getVideoTracks()[0];
    let t=0;
    const timer=setInterval(()=>{
      if(track.readyState==='ended')return clearInterval(timer);
      ctx.fillStyle=color;ctx.fillRect(0,0,width,canvas.height);
      // Same detailed moving pattern in all views.
      for(let i=0;i<380;i++) {
        ctx.fillStyle='hsl('+((i*83)%360)+' 76% 58%)';
        ctx.fillRect((i*67+t*3)%width,60+(i*17)%610,26,32);
      }
      ctx.fillStyle='white';ctx.font='bold 30px system-ui';ctx.fillText('Frame '+t++,60,42);
    },42);
    return track;
  }
  navigator.mediaDevices.getUserMedia=async opts=>{
    const s=new MediaStream();
    if(opts.video)s.addTrack(video(['#0044cc','#007700','#770077'][index],1280));
    if(opts.audio){
      const ac=new AudioContext(),tone=ac.createOscillator(),gain=ac.createGain(),out=ac.createMediaStreamDestination();
      gain.gain.value=.09;tone.frequency.value=500+500*index;tone.connect(gain);gain.connect(out);
      tone.start();await ac.resume();s.addTrack(out.stream.getAudioTracks()[0]);
    }
    return s;
  };
  navigator.mediaDevices.getDisplayMedia=async()=>new MediaStream([video('red',1920)]);
}
async function peer(i) {
  const phone=i===1;
  const page=await browser.newPage({locale:'ru-RU',viewport:phone?{width:360,height:740}:{width:1120,height:720},isMobile:phone,hasTouch:phone});
  page.setDefaultTimeout(9000);
  page.on('pageerror',e=>errors.push(e.message));
  // These tones are noise to the voice filter; com42-voice.mjs covers it.
  await page.addInitScript(()=>{ if (location.search.includes('autojoin=1')) window.Com42Android={post(){}}; }); // the app's bridge
  await page.addInitScript(()=>localStorage.setItem('com42.voice','off'));
  await page.addInitScript(fixtures,i);
  await page.goto(url+(i?'?name=Peer'+i:'?autojoin=1&name=Host#hk='+randomUUID()));
  return page;
}
async function click(page,id) {
  await page.evaluate(()=>wakeHud());
  await page.locator('#'+id).click();
}
async function connect(host,other) {
  await other.click('#lobby .btn-primary');
  await host.waitForFunction(()=>latestWaiting.length===1);
  await host.evaluate(()=>admitFirstWaiting(true));
  await other.waitForFunction(()=>joined&&!isWaiting&&[...peers.values()].every(e=>e.channel?.readyState==='open'));
}
async function stats(page,id) {
  return page.evaluate(async id=>{
    const e=peers.get(id);
    const stats=await e.pc.getStats();
    const inbound=[...stats.values()].filter(r=>r.type==='inbound-rtp'&&r.kind==='video').sort((a,b)=>(b.framesDecoded||0)-(a.framesDecoded||0))[0];
    return {width:e.videoEl.videoWidth,frames:inbound.framesDecoded,bytes:inbound.bytesReceived,time:inbound.timestamp};
  },id);
}
async function sample(page,id) {
  const a=await stats(page,id);
  await page.waitForTimeout(1800);
  const b=await stats(page,id);
  return {width:b.width,frames:b.frames-a.frames,kbps:Math.round(8*(b.bytes-a.bytes)/(b.time-a.time))};
}
async function shot(p,name) { if(process.env.COM42_SHOTS)await p.screenshot({path:process.env.COM42_SHOTS+'/'+name+'.png'}); }
try {
  const host=await peer(0),phone=await peer(1);
  await host.waitForFunction(()=>joined&&amHost);
  await phone.tap('#pickAvatar');
  assert.equal(await phone.locator('#avatarGrid button').count(),27);
  await phone.locator('#avatarGrid [data-kind=fox]').tap();
  await phone.tap('#applyAvatar');
  await phone.reload();
  assert.equal(await phone.evaluate(()=>byId('lobbyAvatar').life.kind),'fox');
  await phone.tap('#pickAvatar');
  await phone.locator('#avatarGrid [data-kind=avo]').tap();
  await phone.uncheck('#keepAvatar');
  await phone.tap('#applyAvatar');
  assert.equal(await phone.evaluate(()=>localStorage.getItem('com42.persona')),'fox');
  await connect(host,phone);
  const hostId=await host.evaluate(()=>myPeerId),phoneId=await phone.evaluate(()=>myPeerId);
  await host.waitForFunction(id=>peers.get(id)?.avatar==='avo',phoneId);
  await click(phone,'camBtn'); await phone.tap('#camMenu [data-cam=black]');
  await host.waitForSelector('.remote.cam-off .avatar-circle svg');
  assert.equal(await host.evaluate(()=>document.querySelector('.remote .avatar-circle').life.kind),'avo');
  await click(phone,'camBtn'); await phone.tap('#camMenu [data-cam=camera]');
  await phone.waitForFunction(id=>peers.get(id)?.videoEl.videoWidth===1280,hostId);
  // Check decoded incoming sound at each endpoint, separately from the recording mix.
  for (const [page,id,hz] of [[phone,hostId,500],[host,phoneId,1000]]) {
    await page.waitForFunction(([id,hz])=>{
      const {analyser,audioEl}=peers.get(id);
      if (!analyser || audioEl.paused || audioEl.muted || !audioEl.currentTime) return false;
      analyser.fftSize=2048;
      const bins=new Uint8Array(analyser.frequencyBinCount);
      analyser.getByteFrequencyData(bins);
      const peak=Math.max(...bins);
      return peak>25 && Math.abs(bins.indexOf(peak)*analyser.context.sampleRate/analyser.fftSize-hz)<35;
    },[id,hz]);
    console.log('Incoming tone',hz);
  }
  const third=await peer(2);
  await connect(host,third);
  const pages=[host,phone,third];
  await Promise.all(pages.map(p=>p.waitForFunction(()=>peers.size===2&&[...peers.values()].every(e=>e.channel?.readyState==='open'&&e.videoEl.videoWidth===512))));
  await phone.evaluate(()=>wakeHud());
  await shot(phone,'grid');
  const small=await sample(phone,hostId);
  await phone.evaluate(()=>wakeHud());
  await phone.tap('#tile-'+hostId);
  await phone.waitForFunction(id=>peers.get(id).videoEl.videoWidth===1280,hostId);
  await phone.waitForTimeout(450);
  const [large,other]=await Promise.all([sample(phone,hostId),sample(third,hostId)]);
  console.log({small,large,other});
  assert(small.frames>1 && large.frames>1 && other.frames>1 && small.kbps<large.kbps && other.width===512);
  // Exercise the real sender preset with one receiver, then independently
  // check a 100-tile layout. This does not stand in for 100 actual peers.
  await third.evaluate(id=>sendControl(peers.get(id),'view:'+cameraLevel(100,false,false)+':off'),hostId);
  await third.waitForFunction(id=>peers.get(id).videoEl.videoWidth===160,hostId);
  const tiny=await sample(third,hostId);
  assert(tiny.frames>1 && tiny.width===160 && tiny.kbps<small.kbps);
  console.log('100-person preset on a real connection',tiny);
  await third.evaluate(id=>{peers.get(id).requestedView=null;requestViews()},hostId);
  assert.equal(await host.evaluate(id=>peers.get(id).micSender.getParameters().encodings[0].maxBitrate,phoneId),48000);
  await phone.evaluate(()=>wakeHud());
  await phone.evaluate(()=>wakeHud()); await phone.tap('#moreBtn'); await phone.tap('#moreDialog [aria-label="Без кнопок"]');
  await phone.waitForTimeout(340);
  assert(await phone.isHidden('#hudDock') && await phone.isHidden('.topbar'));
  await shot(phone,'clean');
  await phone.touchscreen.tap(150,300);
  await phone.waitForSelector('#moreBtn'); await phone.tap('#moreBtn'); await phone.tap('#moreFull');
  await phone.waitForFunction(()=>fullState());
  await phone.evaluate(()=>wakeHud());
  await phone.tap('#moreBtn'); assert.equal(await phone.getAttribute('#moreFull','aria-label'),'Свернуть'); await phone.tap('#moreFull');
  await phone.waitForFunction(()=>!fullState());
  for(const [width,height] of [[320,680],[390,760],[844,390]]){
    await phone.setViewportSize({width,height});
    await phone.evaluate(()=>wakeHud());
    await phone.waitForTimeout(340);
    const bad=await phone.evaluate(()=>[...document.querySelectorAll('#hudDock button')].filter(b=>{
      const r=b.getBoundingClientRect();return r.width&&(r.width<40||r.left<0||r.right>innerWidth+1||r.bottom>innerHeight);
    }).map(b=>[b.id,b.getBoundingClientRect().toJSON(),innerWidth,innerHeight]));
    if(bad.length)console.log('bounds',await phone.evaluate(()=>[document.body,document.documentElement,stageRoot,byId('hudDock'),byId('micBtn')].map(b=>[b.id,b.getBoundingClientRect().x,b.scrollLeft,b.offsetWidth,visualViewport.offsetLeft,visualViewport.scale])));
    assert.deepEqual(bad,[]);
  }
  await phone.setViewportSize({width:390,height:760});
  await click(phone,'moreBtn');await shot(phone,'tools');
  await phone.locator('#moreDialog header button').tap();
  // A second press on the large person fills the display, a tap returns.
  await phone.evaluate(()=>wakeHud());
  await phone.tap('#tile-'+hostId);
  await phone.waitForFunction(()=>view.full && stageRoot.classList.contains('clean'));
  await phone.waitForTimeout(400);
  assert.deepEqual(await phone.evaluate(id=>{const r=byId('tile-'+id).getBoundingClientRect();return [r.left,r.top,r.width-innerWidth,r.height-innerHeight]},hostId),[0,0,0,0]);
  await phone.touchscreen.tap(150,300);
  await phone.waitForFunction(()=>!view.full && document.querySelector('.grid.focused'));
  await phone.evaluate(()=>setView('grid'));
  await phone.waitForFunction(()=>!document.querySelector('.grid.focused'));
  await third.evaluate(()=>executeLeave(false));
  await host.waitForFunction(()=>peers.size===1);
  await click(host,'recordBtn');await host.click('#recordOk');
  await phone.click('#recordCancel');
  await host.waitForFunction(()=>!recordRequest&&!capture);
  await click(host,'recordBtn');await host.click('#recordOk');
  await phone.click('#recordOk');
  await phone.waitForFunction(()=>activeRecorders().length===1);
  await host.waitForTimeout(1800);
  await host.evaluate(()=>startScreenShare('monitor'));
  await phone.waitForFunction(()=>screenVideo.videoWidth===1920);
  await phone.evaluate(()=>wakeHud());
  await phone.evaluate(()=>wakeHud()); await phone.tap('#moreBtn'); await phone.tap('#moreDialog [aria-label="Без кнопок"]');
  await phone.waitForTimeout(350);
  assert(await phone.isHidden('.share-tools')&&await phone.isHidden('#speakerPreview')&&await phone.isVisible('#liveBadge')&&await phone.textContent('#liveBadge')==='● Запись');
  await phone.touchscreen.tap(160,320);
  await phone.waitForSelector('#swapView');
  await host.waitForTimeout(1300);
  await phone.tap('#liveBadge'); await phone.tap('#liveRows button');
  await host.waitForSelector('#saveRecording');
  const pending=host.waitForEvent('download');
  await host.click('#saveRecording');
  const file=await (await pending).path();
  const pcm=execFileSync('ffmpeg',['-v','error','-i',file,'-vn','-t','1.5','-ar','16000','-ac','1','-f','s16le','pipe:1']);
  const power=hz=>{
    let x=0,y=0;
    for(let i=0;i<pcm.length/2;i++){
      const v=pcm.readInt16LE(i*2),a=i*2*Math.PI*hz/16000;
      x+=v*Math.cos(a);y+=v*Math.sin(a);
    }
    return Math.round(Math.hypot(x,y)*2/pcm.length);
  };
  console.log('Audio levels',power(500),power(1000),power(1800));
  assert(power(500)>50 && power(1000)>50 && power(1800)<40);
  const frames=execFileSync('ffmpeg',['-v','error','-i',file,'-an','-vf','scale=32:18','-pix_fmt','rgb24','-f','rawvideo','pipe:1']);
  const end=frames.length-32*18*3;
  assert(end>32*18*3*5&&frames[end]>150&&frames[end+1]<90,'recorded screen pixels');
  const layout=await peer(1);
  await layout.evaluate(()=>{
    byId('lobby').classList.add('hidden');
    const grid=byId('videoGrid');
    for (let i=1;i<100;i++) {
      const t=document.createElement('div');t.id='fake-'+i;t.className='tile remote cam-off';
      t.innerHTML='<div class="cam-placeholder"><div class="avatar-circle"></div></div>';
      t.querySelector('.avatar-circle').textContent='Т';
      grid.append(t);
    }
    updateGridMode();
  });
  for(const [width,height] of [[360,740],[844,390],[1366,800]]) {
    await layout.setViewportSize({width,height});
    await layout.waitForTimeout(200);
    assert(await layout.evaluate(()=>{
      const dock=byId('hudDock').getBoundingClientRect();
      const shown=[...document.querySelectorAll('#videoGrid .tile:not(.offstage)')];
      const more=byId('moreTiles');
      return document.querySelectorAll('#videoGrid .tile').length===100 && !more.hidden &&
        shown.length>=7 && shown.length<=8 && shown.length+Number(more.textContent.match(/\d+/)[0])===100 &&
        [...shown,more].every(el=>{
          const r=el.getBoundingClientRect();
          return r.width>12&&r.height>12&&r.top>=0&&r.left>=0&&r.right<=innerWidth&&r.bottom<=dock.top+1;
        });
    }),'grid overflow '+width);
    await shot(layout,'hundred-'+width);
  }
  assert.deepEqual(errors,[]);
  console.log('Live thumbnails, independent focus, mobile controls, avatars, refusal, consent, video and sound passed');
}finally{if(errors.length)console.log(errors);await browser.close();}
