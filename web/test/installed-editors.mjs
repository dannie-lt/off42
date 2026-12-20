// Test the packaged manifests in a real browser and export and reopen a scan while offline.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import products from '../src/products.json' with { type: 'json' };
import * as engine from '../src/wasm/off42_wasm.js';
import { serveApp } from './serve.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const dir = resolve(process.argv[2] ?? `${root}/dist`);
const server = await serveApp(dir, `${root}/test/fixtures/hosting-headers`);
// An ephemeral persistent context uses a temporary profile. Incognito contexts deliberately forbid PWA installation.
const context = await chromium.launchPersistentContext('', { executablePath: process.env.CHROMIUM_PATH || undefined, acceptDownloads: true });
const installed = [];
const page = await context.newPage();
const cdp = await context.newCDPSession(page);
try {
  const identities = new Set();
  for (const [id, name] of Object.entries(products)) {
    const path = `/app/ru/${id}/`;
    await page.goto(server.origin + path);
    await page.waitForFunction(() => document.body.dataset.ready === 'true');
    await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
    const result = await cdp.send('Page.getAppManifest');
    assert.deepEqual(result.errors, []);
    const manifest = JSON.parse(result.data);
    assert.equal(manifest.short_name, name);
    assert.equal(manifest.scope, path);
    assert.equal(manifest.start_url, path);
    assert.equal(manifest.display, 'standalone');
    identities.add(manifest.id);
    for (const icon of manifest.icons) {
      const png = await readFile(resolve(dir, icon.src.slice('/app/'.length)));
      assert.equal(`${png.readUInt32BE(16)}x${png.readUInt32BE(20)}`, icon.sizes);
    }
    assert.deepEqual((await cdp.send('Page.getInstallabilityErrors')).installabilityErrors, [], `installability of ${name}`);
    assert.equal(await page.locator(`#${id}`).isVisible(), true);
    if (process.argv.includes('--install')) {
      const manifestId = server.origin + manifest.id;
      await cdp.send('PWA.install', { manifestId, installUrlOrBundleUrl: server.origin + path });
      installed.push({ manifestId, path });
      await cdp.send('PWA.changeAppUserSettings', { manifestId, displayMode: 'standalone' });
    }
    console.log(`ok   ${name} (${manifest.id})`);
  }
  assert.deepEqual(Object.values(products).sort(), [
    'CAL42', 'COM42', 'DOC42', 'EML42', 'IMG42', 'LBL42',
    'NOT42', 'PDF42', 'PPT42', 'SCN42', 'XLS42',
  ]);
  assert.equal(identities.size, 11, 'each editor needs a distinct install identity');
  for (const { manifestId, path } of installed) {
    const newPage = context.waitForEvent('page');
    const { targetId } = await cdp.send('PWA.launch', { manifestId });
    const window = await newPage;
    await window.waitForURL(server.origin + path);
    await window.waitForFunction(() => document.body.dataset.ready === 'true');
    const mode = await window.evaluate(() => ['standalone', 'minimal-ui', 'browser', 'fullscreen'].find(value => matchMedia(`(display-mode: ${value})`).matches));
    assert.equal(mode, 'standalone', `launched Chrome window for ${path}`);
    await cdp.send('Target.closeTarget', {targetId});
  }
  if (installed.length) console.log(`ok   ${installed.length} coinstalled Chrome apps launched at their own URL`);
  const path = '/app/ru/scans/';
  await page.goto(server.origin + path);
  await page.waitForFunction(() => document.body.dataset.ready === 'true' && !!navigator.serviceWorker.controller);
  await context.setOffline(true);
  await page.reload();
  await page.waitForFunction(() => document.body.dataset.ready === 'true');
  // Font menus and slide previews request these catalogs even before a font face is needed.
  const catalogsAvailable = await page.evaluate(async () => {
    for (const catalog of ['manifest', 'previews']) {
      const response = await fetch(`/app/fonts/suite/${catalog}.json`, {cache: 'no-store'});
      if (!response.ok || !Object.keys(await response.json()).length) return false;
    }
    return true;
  });
  assert.ok(catalogsAvailable, 'both font catalogs load offline');
  const scans = page.locator('#scans');
  await scans.locator('input[multiple]').setInputFiles([`${root}/test/fixtures/landscape.jpg`, `${root}/test/fixtures/multi-page.pdf`]);
  await scans.locator('li:nth-child(3)').waitFor();
  const before = await scans.locator('li').count();
  assert.ok(before > 2);
  await scans.locator('li').nth(1).getByTitle('Переместить страницу выше').click();
  assert.match(await scans.locator('li').first().textContent(), /multi-page\.pdf/);
  await scans.locator('li').last().getByTitle('Удалить страницу').click();
  const saved = page.waitForEvent('download');
  await scans.getByRole('button', {name:'Сохранить PDF'}).click();
  const file = await saved;
  assert.equal(file.suggestedFilename(), 'Scan.pdf');
  const output = await readFile(await file.path());
  engine.initSync({module: await readFile(`${root}/src/wasm/off42_wasm_bg.wasm`)});
  assert.equal(JSON.parse(engine.pdfInfo(output)).pages, before - 1);
  const {handle} = JSON.parse(engine.pdfOpen(output,''));
  const original = JSON.parse(engine.pdfInfo(await readFile(`${root}/test/fixtures/multi-page.pdf`)));
  const state = JSON.parse(engine.pdfState(handle));
  assert.equal(state.pages.length, original.pages);
  assert.deepEqual(state.pages[1].box, [0, 0, 900, 472.5]); // 1200 x 630 photo at 96 dpi, moved into the second page.
  engine.pdfClose(handle);
  console.log(`ok   SCN42 offline import, reorder, delete, PDF export and reopen (${state.pages.length} pages)`);
} finally {
  try {
    for (const { manifestId } of installed.reverse()) await cdp.send('PWA.uninstall', { manifestId });
  } finally { await context.close(); await server.close(); }
}
