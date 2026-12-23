// The three dots: at every width each function is either in the panel or in the menu, never in both and never lost.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {chromium} from 'playwright';

const browser = await chromium.launch({args:['--use-fake-ui-for-media-stream','--use-fake-device-for-media-stream']});
const twins = {'Участники (P)':['#peopleToggleBtn'],'Показ экрана':['#scrBtn'],'Вид':['#viewBtn'],
  'Сменить камеру':['#flipBtn'],'На весь экран':['#viewBtn'],'👍':['#reactBtn']};
try {
  for (const app of [true,false]) {
    const page = await (await browser.newContext({locale:'ru-RU',permissions:['camera','microphone','clipboard-read','clipboard-write'],hasTouch:!app})).newPage();
    const errors=[]; page.on('pageerror',e=>errors.push(e.message)); page.setDefaultTimeout(15000);
    if (app) await page.addInitScript(()=>{ window.webkit={messageHandlers:{com42:{postMessage(){}}}}; });
    await page.goto('http://127.0.0.1:8787/join/menu-'+randomUUID()+'?autojoin=1&name=A#hk='+randomUUID());
    if (!app) await page.click('#lobby .btn-primary');
    await page.waitForFunction(()=>joined);
    for (const [width,height] of [[1300,720],[1000,640],[870,600],[770,520],[730,480],[640,480],[390,760],[320,568]]) {
      await page.setViewportSize({width,height}); await page.waitForTimeout(250);
      await page.evaluate(()=>{ wakeHud(); openTools(); });
      const seen = await page.evaluate(twins=>{
        const on = e => !!e?.offsetWidth, tiles=[...document.querySelectorAll('#moreDialog .tiles button, #moreDialog .reaction-row button')];
        return Object.entries(twins).map(([name,panel])=>[name, panel.some(q=>[...document.querySelectorAll(q)].some(on)), tiles.some(b=>(b.getAttribute('aria-label')||b.textContent)===name && on(b))]);
      },twins);
      for (const [name,panel,menu] of seen) assert(panel!==menu,`${app?'app':'browser'} ${width}: ${name} panel=${panel} menu=${menu}`);
      const tiles = await page.evaluate(()=>[...document.querySelectorAll('#moreDialog .tiles button')].filter(b=>b.offsetWidth).map(b=>{ const r=b.getBoundingClientRect(); return [b.getAttribute('aria-label'), !!b.querySelector('svg,.face'), r.left>=0 && r.right<=innerWidth && r.top>=0 && r.bottom<=innerHeight]; }));
      assert(tiles.length && tiles.every(([name,icon,inside])=>name && icon && inside),`${width}: ${JSON.stringify(tiles)}`);
      await page.evaluate(()=>closeSheet('moreDialog'));
    }
    // The link from the menu really lands on the clipboard; a finger sees a word, a pointer gets the name in a tip.
    await page.setViewportSize({width:640,height:560}); await page.evaluate(()=>{ wakeHud(); openTools(); });
    await page.click('#moreDialog [aria-label="Скопировать ссылку"]');
    assert.equal(await page.evaluate(()=>navigator.clipboard.readText()),await page.evaluate(()=>location.origin+'/join/'+room));
    await page.evaluate(()=>openTools());
    await page.hover('#voiceToggle');
    assert.equal(await page.textContent('#whoTip'),'Чистый голос: включён');
    await page.click('#moreDialog [aria-label="Вид"]');
    await page.waitForFunction(()=>!byId('viewMenu').hidden);
    assert(await page.evaluate(()=>byId('whoTip').hidden));
    await page.keyboard.press('Escape');
    // Alone: one button calls somebody in. The panel of people starts with the link, and opens from the counter too.
    await page.setViewportSize({width:1280,height:760}); await page.evaluate(()=>wakeHud());
    const link = await page.evaluate(()=>location.origin+'/join/'+room), read = () => page.evaluate(()=>navigator.clipboard.readText()), wipe = () => page.evaluate(()=>navigator.clipboard.writeText('-'));
    if (app) { await wipe(); await page.click('#callIn button'); await page.waitForFunction(async l=>await navigator.clipboard.readText()===l,link); }
    assert(await page.evaluate(()=>[...document.querySelectorAll('.control-strip button')].filter(b=>b.offsetWidth).length)===10,'ten buttons and no more');
    assert(await page.isHidden('#drawBtn'),'nothing to draw on');
    await wipe(); await page.click('#peopleToggleBtn'); await page.click('.invite button'); await page.waitForFunction(async l=>await navigator.clipboard.readText()===l,link);
    assert.equal(await page.textContent('#inviteLink'),link.replace('http://',''));
    await page.click('#peopleToggleBtn'); assert(await page.isHidden('#chatPanel'));
    // A browser that forbids copying shows the link selected.
    await page.evaluate(()=>{ navigator.clipboard.writeText=()=>Promise.reject(Error('no')); return copyLink(); });
    assert.equal(await page.evaluate(()=>getSelection().toString()),link.replace('http://','')); await page.click('#peopleToggleBtn');
    // Three reactions behind one button.
    await page.click('#reactBtn'); await page.evaluate(()=>{ window.sent=[]; const old=spawnWhisperEmoji; spawnWhisperEmoji=e=>{ sent.push(e); old(e); }; });
    await page.click('#reactMenu button:nth-child(2)'); assert.deepEqual(await page.evaluate(()=>sent),['🔥']); assert(await page.isHidden('#reactMenu'));
    await page.click('#reactBtn'); await page.mouse.click(300,300); assert(await page.isHidden('#reactMenu'));
    if (process.env.COM42_SHOTS) { await page.evaluate(()=>{ wakeHud(); byId('toast').classList.add('hidden'); openSidePanel('people'); }); await page.waitForTimeout(400); await page.screenshot({path:process.env.COM42_SHOTS+'/panel-'+(app?'app':'web')+'.png'}); }
    assert.deepEqual(errors,[]); await page.close();
  }
  console.log('Menu: nothing twice, nothing lost, icons at every width');
} finally { await browser.close(); }
