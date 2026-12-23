// The guest chooses the language of the call page: by the browser, by hand, before and during a call.
import assert from 'node:assert/strict';
import { readdir, readFile } from 'node:fs/promises';
import { chromium } from 'playwright';

const relay = process.env.COM42_RELAY || 'http://127.0.0.1:8787';
const url = `${relay}/join/language-${Date.now().toString(36)}`;
const folder = new URL('../com42-guest/assets/lang/1/', import.meta.url);
const lists = Object.fromEntries(await Promise.all((await readdir(folder)).map(async f => [f.replace('.json', ''), JSON.parse(await readFile(new URL(f, folder)))])));
const russian = /[А-Яа-яЁё]/;

// 1. Every phrase on the page has a translation in every list, with the same places for values.
const page = await readFile(new URL('../com42-guest/index.html', import.meta.url), 'utf8');
const used = new Set([...page.matchAll(/(?<![\w$])T\('((?:[^'\\]|\\.)*)'\)/g)].map(m => m[1]).filter(k => russian.test(k)));
for (const [name, list] of Object.entries(lists)) {
  for (const key of used) assert.ok(list[key], `${name}: "${key}" is not translated`);
  assert.deepEqual(Object.keys(list).sort(), Object.keys(lists.en).sort(), name);
  for (const [k, v] of Object.entries(list)) assert.deepEqual((v.match(/\{\d\}/g) || []).sort(), (k.match(/\{\d\}/g) || []).sort(), `${name}: ${k}`);
}
console.log(Object.keys(lists).length, 'lists,', used.size, 'phrases in the script');

const browser = await chromium.launch({ args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'] });
const errors = [];
const open = async (locale, address = url, options = {}) => {
  const context = await browser.newContext({ locale, viewport: { width: 1100, height: 760 }, ...options });
  const page = await context.newPage(); page.on('pageerror', e => errors.push(e.message));
  await page.goto(address); await page.waitForFunction(() => !document.documentElement.classList.contains('lang-wait'));
  return page;
};
// Visible words and hints that are still Russian. Language names and what people typed do not count.
const left = page => page.evaluate(() => {
  const out = [], ru = /[А-Яа-яЁё]/;
  const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let n; n = walk.nextNode();) if (ru.test(n.data) && !n.parentElement.closest('script,style,option')) out.push(n.data.trim());
  for (const e of document.querySelectorAll('[title],[aria-label],[placeholder]')) for (const a of ['title', 'aria-label', 'placeholder']) if (ru.test(e.getAttribute(a) || '')) out.push(a + ': ' + e.getAttribute(a));
  return out;
});
try {
  // 2. The browser's language, an unknown one, and one named in the link.
  const [en, tw, sw, link] = await Promise.all([open('en-GB'), open('zh-TW'), open('sw-KE'), open('ru-RU', url + '?lang=de')]);
  assert.deepEqual([await en.evaluate(() => language), await tw.evaluate(() => language), await sw.evaluate(() => language), await link.evaluate(() => language)], ['en', 'zh-Hant', 'en', 'de']);
  assert.equal(await en.textContent('#joinBtn'), lists.en['Войти в звонок']);
  assert.equal(await en.inputValue('#nameInput'), 'Guest');
  assert.deepEqual(await left(en), []);

  // 3. Every language fits the lobby of a phone.
  const phone = await open('en-GB', url, { viewport: { width: 360, height: 720 } });
  for (const name of [...Object.keys(lists), 'ru']) {
    await phone.selectOption('#langPick', name);
    await phone.waitForFunction(n => language === n && document.documentElement.lang === n, name);
    assert.equal(await phone.textContent('#joinBtn'), name === 'ru' ? 'Войти в звонок' : lists[name]['Войти в звонок']);
    if (name !== 'ru') assert.deepEqual(await left(phone), [], name);
    assert.deepEqual(await phone.evaluate(() => [...document.querySelectorAll('#lobby button, #lobby h1, #lobby h2, #lobby p, #lobby .card')].filter(e => e.offsetWidth && (e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline' || e.getBoundingClientRect().right > innerWidth)).map(e => e.id || e.className || e.textContent)), [], name + ' fits');
  }
  await phone.selectOption('#langPick', 'fr'); await phone.waitForFunction(() => language === 'fr');
  await phone.reload(); await phone.waitForFunction(() => language === 'fr');
  console.log('Browser language, link, all lists and memory passed');

  // The Mac app offers whole screens only when it can answer the system's question about them.
  for (const [menu, screens, hidden] of [[false, undefined, false], [true, undefined, true], [true, false, true], [true, true, false]]) {
    assert.equal(await phone.evaluate(([m, s]) => { window.COM42_MENU_BAR = m; window.COM42_SCREENS = s; openSharePicker(); const h = getComputedStyle(screenShare).display === 'none'; shareModal.classList.add('hidden'); return h; }, [menu, screens]), hidden);
  }

  // 4. A call: two languages at once, changed on the way.
  await en.fill('#nameInput', 'Ann'); await en.click('#joinBtn'); await en.waitForFunction(() => joined);
  await link.fill('#nameInput', 'Max'); await link.click('#joinBtn'); await link.waitForFunction(() => joined);
  await en.waitForFunction(() => latestWaiting.length);
  assert.deepEqual(await left(en), []); assert.deepEqual(await left(link), []);   // the waiting room, both sides
  await en.evaluate(() => admitAllWaiting());
  await en.waitForFunction(() => [...peers.values()].some(e => e.pc.connectionState === 'connected'), null, { timeout: 20000 });
  await en.waitForTimeout(1500);
  await en.evaluate(() => { openTools(); toggleMic(); toggleCam(); });
  assert.deepEqual(await left(en), []); assert.deepEqual(await left(link), []);
  await en.selectOption('#langMenu', 'pl'); await en.waitForFunction(() => language === 'pl');
  assert.equal(await en.getAttribute('#moreShare','aria-label'), lists.pl['Показ экрана']);
  await en.waitForTimeout(1500);
  const english = new Set(Object.values(lists.en)), same = new Set(Object.values(lists.pl));
  const stale = await en.evaluate(() => { const o = []; const w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT); for (let n; n = w.nextNode();) if (!n.parentElement.closest('script,style,option')) o.push(n.data.trim());
    for (const e of document.querySelectorAll('[title],[aria-label]')) o.push(e.title, e.getAttribute('aria-label')); return o; });
  assert.deepEqual([...new Set(stale)].filter(t => t && t.length > 1 && english.has(t) && !same.has(t)), [], 'nothing stays in the old language');
  assert.ok(await en.evaluate(() => [...peers.values()][0].pc.connectionState === 'connected'));
  assert.deepEqual(errors, []);
  console.log('Language changed during a call passed');
} finally { await browser.close(); }
