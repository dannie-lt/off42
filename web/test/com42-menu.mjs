// The three dots: at every width each function is either in the panel or in the menu, never in both and never lost.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {chromium} from 'playwright';

const browser = await chromium.launch({args:['--use-fake-ui-for-media-stream','--use-fake-device-for-media-stream']});
const twins = {'Скопировать ссылку':['#copyBtn'],'Участники (P)':['#peopleToggleBtn'],'Показ экрана':['#scrBtn'],'Вид':['#viewBtn','#viewActions'],'Рисовать на экране':['#drawBtn'],
  'Сменить камеру':['#flipBtn'],'На весь экран':['#fsBtn','#mobileFull'],'Без кнопок':['#cleanBtn'],'👍':['.whisper-btn']};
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
    // A browser this narrow has the view button above the panel, the app has it only here.
    if (app) await page.click('#moreDialog [aria-label="Вид"]'); else { await page.click('#moreDialog header button'); await page.click('#viewActions button'); }
    await page.waitForFunction(()=>!byId('viewMenu').hidden);
    assert(await page.evaluate(()=>byId('whoTip').hidden));
    assert.deepEqual(errors,[]); await page.close();
  }
  console.log('Menu: nothing twice, nothing lost, icons at every width');
} finally { await browser.close(); }
