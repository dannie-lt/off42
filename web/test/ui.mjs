// Headless browser test of the production build: serves it at /app/ with the headers off42.cc sends
// (the hosting headers, including Content-Security-Policy), drives the page in headless Chromium
// (Playwright) and checks the loading screen, the app shell (drawer, language menu, help, home screens with recent
// files), every editor through its menus and toolbar (documents, spreadsheets, presentations, PDF), conversions and
// downloads, printing, creating and editing documents and spreadsheets (typing, styles, formulas, rows, Undo/Redo,
// Edited/Saved, downloads checked by reopening them through the engine), the tool screens (LBL42 labels; signatures and stamps through PDF ▸ Sign), languages and right-to-left layout,
// the dark theme and the phone layout, and that the page makes no request outside its own origin.
// Run after `npm run build`; pass `--dir release/app` to test the copy published on the site,
// `--url <app URL>` to test an app served elsewhere (for example `npx wrangler dev` in the site checkout), and
// `--screenshots <dir>` to save screenshots of the main screens.
// CHROMIUM_PATH may point at an existing headless Chromium; otherwise Playwright's own build is used
// (`npx playwright install chromium`). For the WebKit touch scenarios, see the --webkit --only command in README.md.
import { mkdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join, resolve } from 'node:path';
import assert from 'node:assert/strict';
import { serveApp } from './serve.mjs';
import { chromium, webkit } from 'playwright';
import { checkDocumentSaveQueue } from './document-save.mjs';
import { documentComposition, fullSheetPrint, pdfText, printWorkbookLayout, pickBeforeEngine } from './editor-regressions.mjs';
import { checkChatButton, checkDocumentChat } from './assistant-chat.mjs';
import { checkUtilityChats } from './assistant-utilities.mjs';
import { checkScanAssistant } from './scan-assistant.mjs';
import { checkAssistantObjects } from './assistant-objects.mjs';
import { checkImageChat, checkPdfChat, checkSlideChat } from './assistant-file-actions.mjs';
import { checkImageEditor, checkImageFilmstrip, checkImagePhone, checkImageProvenance } from './images-ui.mjs';
import { checkDocumentEditor } from './documents-ui.mjs';
import { checkNumberTab, checkRulerDrag, checkRulerIndents, checkSaveInPlace, checkScanThumbnails, checkSlideToolbar, checkStatusBar, checkTemplates } from './frame-ui.mjs';
import { fileSave, saveAsFormat, withoutFilePickers } from './frame.mjs';
import { checkCalendar, checkCalls, checkMail, checkNotes } from './comm-ui.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const fixtures = join(root, 'test', 'fixtures');
const arg = (name) => (process.argv.includes(name) ? process.argv[process.argv.indexOf(name) + 1] : undefined);
const dir = resolve(arg('--dir') ?? join(root, 'dist'));
const shots = arg('--screenshots') ? resolve(arg('--screenshots')) : undefined;
if (shots) mkdirSync(shots, { recursive: true });
const server = arg('--url') ? { origin: new URL(arg('--url')).origin, close: async () => {} }
  : await serveApp(dir, arg('--headers') ?? join(root, 'test/fixtures/hosting-headers'));
const origin = server.origin;
const app = arg('--url') ?? `${origin}/app/`;
console.log(`testing ${app}${arg('--url') ? '' : ` (serving ${dir})`}`);
const browser = process.argv.includes('--webkit')
  ? await webkit.launch({ headless: true })
  : await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH || undefined });
let failed = false;
const foreign = [];
const errors = [];

async function newPage(options = {}) {
  const context = await browser.newContext({ acceptDownloads: true, viewport: { width: 1440, height: 900 }, ...options });
  await context.addInitScript(withoutFilePickers);
  const page = await context.newPage();
  page.on('request', (request) => {
    const url = request.url();
    if (!url.startsWith(origin) && !/^(data|blob|about):/.test(url)) foreign.push(url);
  });
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (msg) => msg.type() === 'error' && errors.push(msg.text()));
  return page;
}

// Waits until the app is ready and returns what the loading screen shows at that moment (it fades out afterwards).
const ready = async (page) => (await page.waitForFunction(() => document.body.dataset.ready === 'true' && {
  text: document.getElementById('splash-text')?.textContent, value: document.getElementById('splash')?.getAttribute('aria-valuenow'),
}, null, { timeout: 90_000 })).jsonValue();
const shoot = async (page, name) => {
  if (!shots) return;
  await page.waitForSelector('#splash', { state: 'detached' });
  await page.waitForTimeout(250); // let entrance animations settle
  await page.screenshot({ path: join(shots, `${name}.png`) });
};
/** Asserts that two visible elements do not overlap. */
const clearOf = async (page, a, b) => {
  const [boxA, boxB] = [await page.locator(a).boundingBox(), await page.locator(b).boundingBox()];
  assert.ok(boxA && boxB, `${a} and ${b} are visible`);
  const overlap = boxA.x < boxB.x + boxB.width && boxB.x < boxA.x + boxA.width
    && boxA.y < boxB.y + boxB.height && boxB.y < boxA.y + boxA.height;
  assert.ok(!overlap, `${a} ${JSON.stringify(boxA)} overlaps ${b} ${JSON.stringify(boxB)}`);
};
/** Waits for a slide drawing whose title (the heading of its SVG text) is exactly `text`. */
const slideHeading = (page, text, scope = '#presentations .slide-svg-host') =>
  page.locator(scope).getByRole('heading', { name: text, exact: true }).waitFor();
/** Share of dark pixels and the number of distinct colours (4 bits a channel) in a screenshot of an element. */
const slidePixels = async (page, selector) => {
  const png = await page.locator(selector).screenshot();
  return page.evaluate(async (b64) => {
    const img = new Image();
    img.src = `data:image/png;base64,${b64}`;
    await img.decode();
    const canvas = Object.assign(document.createElement('canvas'), { width: img.width, height: img.height });
    const g = canvas.getContext('2d');
    g.drawImage(img, 0, 0);
    const d = g.getImageData(0, 0, img.width, img.height).data;
    let dark = 0;
    const colors = new Set();
    for (let i = 0; i < d.length; i += 4) {
      if (d[i] + d[i + 1] + d[i + 2] < 300) dark++;
      colors.add(((d[i] >> 4) << 8) | ((d[i + 1] >> 4) << 4) | (d[i + 2] >> 4));
    }
    return { dark: dark / (d.length / 4), colors: colors.size };
  }, png.toString('base64'));
};
// --only <regex>: run only the steps whose names match (steps that build on earlier ones may then fail).
const only = arg('--only') ? new RegExp(arg('--only')) : undefined;
// --keep-going: a failed step is reported and the next ones still run (for test/levels.mjs; a step that shares the
// page with the failed one may then fail too). Without it the first failure ends the run.
const keepGoing = process.argv.includes('--keep-going');
const step = async (name, fn) => {
  if (only && !only.test(name)) return;
  if (!keepGoing) {
    await fn();
    console.log(`ok   ${name}`);
    return;
  }
  try {
    await fn();
    console.log(`ok   ${name}`);
  } catch (error) {
    failed = true;
    console.log(`FAIL ${name}\n${error?.stack ?? error}`);
  }
};

/** Helpers bound to one page. */
function driver(page) {
  const open = (section, file, buffer) => page.setInputFiles(`#file-input-${section}`,
    buffer ? { name: file, mimeType: 'application/octet-stream', buffer } : join(fixtures, file));
  // The editor is shown with the file's name (without extension) in the title row, its format badge and menus.
  const opened = (section, file) => page.waitForFunction(([section, file]) => {
    const editor = document.querySelector(`#${section} .editor:not([hidden])`);
    const dot = file.lastIndexOf('.');
    return editor && editor.querySelector('.file-name')?.value === file.slice(0, dot)
      && editor.querySelector('.format-badge')?.textContent === file.slice(dot)
      && editor.querySelector('.menubar .menubar-item') && !editor.querySelector('.editor-body > .loading');
  }, [section, file]);
  const downloadBytes = async (click) => {
    const [download] = await Promise.all([page.waitForEvent('download'), click()]);
    return { name: download.suggestedFilename(), bytes: readFileSync(await download.path()) };
  };
  /** Clicks through the menu bar: menu(section, ['File', 'Save As…']). */
  const menu = async (section, path) => {
    await page.click(`#${section} .menubar-item:text-is("${path[0]}")`);
    for (const label of path.slice(1)) {
      await page.locator(`.menu .menu-item:has(.menu-label:text-is("${label}"))`).last().click();
    }
  };
  // No Download as ▸ any more: every app saves other formats through the same File ▸ Save As… sheet.
  const downloadAs = (section, label) => downloadBytes(() => saveAsFormat(page, section, label));
  /** DOC42's File ▸ Save As…: chooses the format by extension and saves (the download). */
  const saveAs = (section, ext) => downloadBytes(async () => {
    await menu(section, ['File', 'Save As…']);
    await page.waitForSelector('dialog.save-as-dialog[open]');
    await page.selectOption('dialog.save-as-dialog select', ext);
    await page.click('dialog.save-as-dialog button[type="submit"]');
  });
  const go = async (id) => {
    // Exercise the actual tool link without closing the current file. The separate drawer test checks its visible UI.
    await page.locator('#drawer .drawer-app[data-app="'+id+'"]').evaluate(link => link.click());
    await page.waitForSelector(`#${id}:not([hidden])`);
  };
  return { open, opened, downloadBytes, menu, downloadAs, saveAs, go };
}

try {
  const page = await newPage();
  const { open, opened, downloadBytes, menu, downloadAs, saveAs, go } = driver(page);

  await step('loading screen with progress, then the engine runs in a worker under /app/ with the site headers', async () => {
    const wasm = page.waitForResponse((r) => r.url().endsWith('.wasm'));
    const response = await page.goto(app);
    assert.match(response.headers()['content-security-policy'] ?? '', /script-src 'self' 'wasm-unsafe-eval'/);
    const splash = await ready(page);
    assert.deepEqual(splash, { text: 'Loading the OFF42 engine… 100%', value: '100' });
    assert.equal((await wasm).headers()['content-type'], 'application/wasm');
    assert.ok(page.workers().length >= 1, 'the engine runs in a Web Worker');
    assert.match(await page.textContent('#engine-version'), /\d+\.\d+\.\d+/);
    assert.equal(await page.getAttribute('html', 'lang'), 'en');
    await page.waitForSelector('#splash', { state: 'detached' });
  });

  await step('Documents start window: left column (icon, DOC42, name, New, Open File…, privacy, settings), one flat Recent list', async () => {
    const side = '#documents .home-side';
    await page.waitForSelector(`${side} .app-title h1:text-is("Documents")`);
    assert.equal(await page.textContent(`${side} .app-code`), 'DOC42');
    // DOC42 templates (Letter, Contract, Résumé, Report, Memo, Meeting Minutes, as on the Mac): From Template… after New.
    assert.deepEqual(await page.locator(`${side} .home-actions button:visible`).evaluateAll((buttons) => buttons.map((b) => b.querySelector('span').textContent)),
      ['New document', 'From Template…', 'Open File…'], 'New document (primary), From Template…, then Open File…');
    assert.match(await page.getAttribute(`${side} .home-open`, 'title'), /\((⌘|Ctrl\+)O\)$/);
    assert.match(await page.getAttribute(`${side} .home-new`, 'title'), /\((⌥⌘|Ctrl\+Alt\+)N\)$/);
    assert.equal(await page.locator('#documents :is(.home-tab, [role="tablist"])').count(), 0, 'no New/Recent tabs');
    assert.equal(await page.textContent('#documents .home-heading'), 'Recent');
    await page.waitForSelector('#documents .recent-empty:text-is("Files you open appear here.")');
    assert.ok(await page.locator('#documents .recent-empty-box button:has-text("Open File…")').isVisible(), 'the empty list offers Open File…');
    assert.equal(await page.textContent('#documents .home-privacy'), 'Files stay on your computer. The app also works offline.');
    assert.ok(await page.locator(`${side} .settings-button`).isVisible() && await page.locator(`${side} .menu-button`).isVisible());
    assert.equal(await page.locator('.sidebar').count(), 0, 'no permanent sidebar');
    // Open File… opens the file picker (the input, as the File System Access picker is hidden in these tests).
    const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('#documents .home-open')]);
    assert.equal(chooser.isMultiple(), false);
    await shoot(page, '01-documents-home');
  });

  await step('start window in every app: the same left column (code, name, New, From Template… where there are templates, Open File…), '
    + 'one Recent list of cards with where each file is kept; pin, remove; picture thumbnails in Images', async () => {
    const fresh = await newPage();
    try {
      // [code, name, New label, has templates, a recent file]; Images creates nothing; PDF puts Open first.
      const apps = {
        documents: ['DOC42', 'Documents', 'New document', true, 'notes.docx'],
        spreadsheets: ['XLS42', 'Spreadsheets', 'New spreadsheet', true, 'budget.xlsx'],
        presentations: ['PPT42', 'Presentations', 'New presentation', true, 'talk.pptx'],
        lbl42: ['LBL42', 'Labels', 'New label', true, 'jars.lbl42'],
        images: ['IMG42', 'Images', null, false, 'photo.png'],
        pdf: ['PDF42', 'PDF', 'New document', false, 'form.pdf'],
      };
      const fd = driver(fresh);
      await fresh.goto(`${app}en/documents/`);
      await ready(fresh);
      for (const [id, [code, name, newLabel, templates]] of Object.entries(apps)) {
        await fd.go(id);
        const home = `#${id} .home`;
        await fresh.waitForSelector(`${home} .home-side .app-title h1:text-is("${name}")`);
        assert.equal(await fresh.textContent(`${home} .app-code`), code);
        const side = await fresh.locator(`${home} .home-side`).boundingBox();
        assert.ok(side.x === 0 && side.width >= 240 && side.width <= 300, `${id}: the left column ${JSON.stringify(side)}`);
        const settings = await fresh.locator(`${home} .home-side .settings-button`).boundingBox();
        assert.ok(settings && settings.y > side.y + side.height / 2, `${id}: the settings at the bottom of the column`);
        const actions = await fresh.locator(`${home} .home-actions button:visible`).evaluateAll((buttons) => buttons.map((b) =>
          [b.classList.contains('pill-button') ? 'primary' : 'secondary', b.className.match(/home-(new|open|template)/)[1], b.querySelector('span').textContent]));
        const expected = !newLabel ? [['primary', 'open', 'Open File…']]
          : id === 'pdf' ? [['primary', 'open', 'Open File…'], ['secondary', 'new', newLabel]]
            : [['primary', 'new', newLabel], ...(templates ? [['secondary', 'template', 'From Template…']] : []), ['secondary', 'open', 'Open File…']];
        assert.deepEqual(actions, expected, id);
        assert.equal(await fresh.locator(`${home} :is([role="tablist"], .home-tab)`).count(), 0, `${id}: no tabs`);
        assert.equal(await fresh.textContent(`${home} .home-heading`), 'Recent');
        await fresh.waitForSelector(`${home} .recent-empty:text-is("Files you open appear here.")`);
      }
      // LBL42: From Template… opens the template chooser (Print on, categories, templates) in a sheet, the blank label first.
      await fd.go('lbl42');
      await fresh.click('#lbl42 .home-template');
      await fresh.waitForSelector('dialog.templates-window[open] .lbl-choose .lbl-home-target');
      assert.equal(await fresh.locator('dialog.templates-window .lbl-cat').count(), 3);
      await fresh.waitForSelector('dialog.templates-window .lbl-cards .lbl-card');
      assert.equal(await fresh.getAttribute('dialog.templates-window .lbl-card >> nth=0', 'data-template'), 'blank');
      await fresh.keyboard.press('Escape');
      await fresh.waitForSelector('dialog.templates-window', { state: 'detached' });
      // Recent files: one card each with the date and where the browser keeps it (entries from an earlier visit with
      // nothing kept must be chosen again); the search filters; pin moves a card first, Remove forgets it.
      await fresh.evaluate((list) => localStorage.setItem('off42.recent', JSON.stringify(list.map(([app, name], i) => ({ app, name, size: 1234, at: Date.now() - i * 1000 })))),
        [...Object.entries(apps).map(([id, spec]) => [id, spec[4]]), ['documents', 'older.docx']]);
      for (const [id, spec] of Object.entries(apps)) {
        await fresh.goto(`${app}en/${id}/`);
        await ready(fresh);
        const home = `#${id} .home`;
        assert.ok(await fresh.locator(`${home} .home-search`).isVisible(), id);
        assert.ok((await fresh.locator(`${home} .recent-row .name`).allTextContents()).includes(spec[4]), id);
        assert.match(await fresh.textContent(`${home} .recent-row .recent-meta >> nth=0`), / · Choose again$/, id);
      }
      await fresh.goto(`${app}en/documents/`);
      await ready(fresh);
      const names = () => fresh.locator('#documents .recent-row .name').allTextContents();
      assert.deepEqual(await names(), ['notes.docx', 'older.docx']);
      await fresh.fill('#documents .home-search input', 'old');
      assert.deepEqual(await names(), ['older.docx']);
      await fresh.fill('#documents .home-search input', '');
      await fresh.click('#documents .recent-row:has-text("older.docx") .recent-more');
      await fresh.locator('.menu .menu-item:has(.menu-label:text-is("Pin"))').click();
      assert.deepEqual(await names(), ['older.docx', 'notes.docx'], 'pinned first');
      assert.equal(await fresh.locator('#documents .recent-row.pinned .recent-pin').count(), 1);
      await fresh.click('#documents .recent-row:has-text("notes.docx") .recent-more');
      await fresh.locator('.menu .menu-item:has(.menu-label:text-is("Remove from list"))').click();
      assert.deepEqual(await names(), ['older.docx']);
      // Images: a picture opened here is kept (handle or private copy) with a thumbnail; the earlier entry has a sketch.
      await fd.go('images');
      await fd.open('images', 'landscape.jpg');
      await fd.opened('images', 'landscape.jpg');
      await fd.menu('images', ['File', 'Close']);
      await fresh.waitForSelector('#images .home:not([hidden]) .recent-grid');
      assert.deepEqual(await fresh.locator('#images .recent-row .name').allTextContents(), ['landscape.jpg', 'photo.png']);
      await fresh.waitForFunction(() => document.querySelector('#images .recent-row .recent-thumb img')?.naturalWidth > 0);
      assert.match(await fresh.textContent('#images .recent-row >> nth=0 >> .recent-meta'), / · (Kept in this browser|On this computer)$/);
      assert.equal(await fresh.locator('#images .recent-row:has-text("photo.png") .recent-sketch').count(), 1);
      await shoot(fresh, '04-images-recent');
    } finally { await fresh.context().close(); }
  });

  await step('New as on the Mac: PDF makes a one-page A4 PDF that edits, downloads and reopens; Presentations offers the blank deck '
    + 'and six theme cards drawn by the core, and a theme card opens a new deck in that theme', async () => {
    const fresh = await newPage();
    try {
      const fd = driver(fresh);
      await fresh.goto(`${app}en/pdf/`);
      await ready(fresh);
      // PDF: New document (after Open File…) creates at once: one empty A4 page in the editor.
      assert.equal(await fresh.textContent('#pdf .home-new > span'), 'New document');
      await fresh.click('#pdf .home-new');
      await fd.opened('pdf', 'Untitled document.pdf');
      const pages = (n) => fresh.waitForFunction((n) => document.querySelectorAll('#pdf .pdf-page').length === n
        && document.querySelector('#pdf .pdf-page.ready'), n);
      await pages(1);
      const size = await fresh.locator('#pdf .pdf-page').first().boundingBox();
      assert.ok(Math.abs(size.height / size.width - 297 / 210) < 0.01, `an A4 page ${JSON.stringify(size)}`);
      const plain = await fd.downloadBytes(() => fileSave(fresh, 'pdf'));
      assert.equal(plain.name, 'Untitled document.pdf');
      assert.equal(plain.bytes.subarray(0, 5).toString(), '%PDF-');
      // The new file edits through the pdf42 core and downloads; both files reopen with their pages.
      await fd.menu('pdf', ['Insert', 'Insert blank page']);
      await pages(2);
      const edited = await fd.downloadBytes(() => fileSave(fresh, 'pdf'));
      await fd.menu('pdf', ['File', 'Close']);
      await fd.open('pdf', 'reopened.pdf', edited.bytes);
      await fd.opened('pdf', 'reopened.pdf');
      await pages(2);
      await fd.menu('pdf', ['File', 'Close']);
      await fd.open('pdf', 'plain.pdf', plain.bytes);
      await fd.opened('pdf', 'plain.pdf');
      await pages(1);
      await fd.menu('pdf', ['File', 'Close']);

      // Presentations: the blank deck, then one card per theme with its title slide drawn by the core.
      // From Template… opens the templates window (a sheet), the blank deck first.
      await fd.go('presentations');
      await fresh.click('#presentations .home-template');
      const cards = fresh.locator('dialog.templates-window[open] .new-card');
      await fresh.waitForFunction(() => document.querySelectorAll('dialog.templates-window .theme-card .new-card-slide svg').length === 6, null, { timeout: 30_000 });
      assert.deepEqual(await cards.locator('.new-card-label').allTextContents(),
        ['New presentation', 'Classic', 'Midnight', 'Sunrise', 'Forest', 'Slate', 'Paper']);
      assert.deepEqual(await fresh.locator('dialog.templates-window .theme-card .new-card-text').allTextContents(), Array(6).fill('Theme'));
      const midnight = 'dialog.templates-window .theme-card[data-theme="Midnight"]';
      assert.equal(await fresh.locator(`${midnight} .new-card-slide svg [fill="#141b2d"]`).count() > 0, true, 'the preview is drawn in the theme');
      await fresh.click(midnight);
      await fd.opened('presentations', 'Untitled presentation.pptx');
      await fresh.waitForSelector('#presentations .slide-svg-host svg');
      assert.ok(await fresh.locator('#presentations .slide-svg-host svg [fill="#141b2d"]').count() > 0, 'the slide has the theme background');
      assert.equal(await fresh.getAttribute('#presentations .slide-theme[aria-checked="true"]', 'aria-label'), 'Midnight');
      assert.equal(await fresh.locator('#presentations button[aria-label^="Undo"]:not([disabled])').count(), 0, 'the theme is not an Undo step');
      await fd.menu('presentations', ['File', 'Close']);
      if (await fresh.locator('#confirm[open]').count()) await fresh.click('#confirm-ok');
      // The blank card opens a deck without a theme.
      await fresh.click('#presentations .home-template');
      await fresh.click('dialog.templates-window .blank-tile');
      await fd.opened('presentations', 'Untitled presentation.pptx');
      assert.equal(await fresh.getAttribute('#presentations .slide-theme[aria-checked="true"]', 'aria-label'), 'No theme');
      await shoot(fresh, '05-presentations-new');
    } finally { await fresh.context().close(); }
  });

  await step('drawer: opens from ☰, traps focus, closes with Esc and with the scrim, switches apps', async () => {
    const drawer = page.locator('#drawer');
    await page.click('#documents .menu-button');
    await page.waitForSelector('#drawer[open]');
    assert.deepEqual(await drawer.locator('.drawer-app').evaluateAll(links => links.map(a => a.dataset.app)),
      ['documents', 'spreadsheets', 'presentations', 'images', 'pdf', 'scans', 'lbl42', 'mail', 'calls', 'calendar', 'notes']);
    assert.equal(await page.getAttribute('#drawer .drawer-app[data-app="documents"]', 'aria-current'), 'page');
    assert.match(await page.getAttribute('#drawer-download', 'href'), /^\/en\/download\/$/);
    assert.match(await page.textContent('#drawer .engine-version'), /OFF42 engine \d+\.\d+\.\d+ · WebAssembly/);
    for (let i = 0; i < 12; i++) await page.keyboard.press('Tab');
    assert.ok(await page.evaluate(() => document.getElementById('drawer').contains(document.activeElement)), 'focus stays in the drawer');
    await page.keyboard.press('Shift+Tab');
    assert.ok(await page.evaluate(() => document.getElementById('drawer').contains(document.activeElement)), 'focus stays in the drawer (backwards)');
    await shoot(page, '02-drawer');
    await page.keyboard.press('Escape');
    await drawer.waitFor({ state: 'hidden' });
    await page.click('#documents .menu-button');
    await page.waitForSelector('#drawer[open]');
    await page.mouse.click(1000, 450); // the scrim
    await drawer.waitFor({ state: 'hidden' });
    await page.click('#documents .menu-button');
    await page.click('#drawer .drawer-app[data-app="spreadsheets"]');
    await page.waitForURL(/\/spreadsheets\/$/);
    await drawer.waitFor({ state: 'hidden' });
    await page.waitForSelector('#spreadsheets .home .app-title h1:text-is("Spreadsheets")');
    assert.ok(await page.locator('#documents').isHidden());
    await page.click('#spreadsheets .menu-button');
    await page.click('#drawer .drawer-app[data-app="documents"]');
    await page.waitForURL(/\/documents\/$/);
  });

  await step('editor app logo, drawer Home, and toolbar New/Open switch apps and create or open any file from inside an open editor', async () => {
    const tab = await newPage({ locale: 'ru-RU' });
    try {
      await tab.goto(`${app}ru/documents/`);
      await ready(tab);
      // Top-left app switcher on the start window opens the drawer right next to DOC42 / Документы.
      await tab.click('#documents .home-side .app-switch-button');
      await tab.waitForSelector('#drawer[open]');
      assert.equal(await tab.locator('#drawer .drawer-home').isHidden(), true, 'already on the start window');
      await tab.keyboard.press('Escape');
      await tab.locator('#drawer').waitFor({ state: 'hidden' });
      // Russian settings popover segmented buttons fit without vertical clipping.
      await tab.click('#documents .settings-button');
      await tab.waitForSelector('dialog.settings-popover[open]');
      const segOverflow = await tab.locator('dialog.settings-popover .kit-segmented button').evaluateAll((bs) =>
        bs.filter((b) => b.scrollHeight > b.clientHeight + 1).map((b) => b.textContent));
      assert.deepEqual(segOverflow, [], 'Russian theme segmented buttons fit without clipping');
      await tab.keyboard.press('Escape');

      // Create a new DOC42 document; the editor bar now starts with the clickable app logo button.
      await tab.click('#documents .home-new');
      await tab.waitForSelector('#documents .editor:not([hidden]) .doc-page');
      const logoBtn = tab.locator('#documents .editor-bar .app-logo-button');
      assert.ok(await logoBtn.isVisible());
      assert.equal(await logoBtn.getAttribute('aria-expanded'), 'false');
      await logoBtn.click();
      await tab.waitForSelector('#drawer[open]');
      assert.equal(await logoBtn.getAttribute('aria-expanded'), 'true');
      assert.ok(await tab.locator('#drawer .drawer-home').isVisible(), 'drawer offers Start window when an editor is open');
      assert.ok(await tab.locator('#drawer .drawer-open').isVisible(), 'drawer offers Open File…');
      // Return to DOC42's start window from the drawer.
      await tab.click('#drawer .drawer-home');
      await tab.waitForSelector('#documents .home:not([hidden])');
      assert.equal(await tab.locator('#documents .editor').isHidden(), true);

      // Reopen a blank DOC42 document, then create a new XLS42 spreadsheet directly from the toolbar New button.
      await tab.click('#documents .home-new');
      await tab.waitForSelector('#documents .editor:not([hidden]) .doc-page');
      await tab.click('#documents .editor-bar .new-file-button');
      const newLabels = await tab.locator('.menu .menu-item .menu-label').allTextContents();
      assert.ok(newLabels.includes('Новый документ') && newLabels.includes('Новая таблица') && newLabels.includes('Новая презентация'),
        newLabels.join(', '));
      await tab.click('.menu .menu-item:has(.menu-label:text-is("Новая таблица"))');
      await tab.waitForURL(/\/spreadsheets\/$/);
      await tab.waitForSelector('#spreadsheets .editor:not([hidden]) td[data-ref="A1"]');
      // Sheet tabs hang from the top of .sheet-bar (attached to the grid, not the bottom status bar).
      const tabHang = await tab.evaluate(() => {
        const bar = document.querySelector('#spreadsheets .sheet-bar').getBoundingClientRect();
        const active = document.querySelector('#spreadsheets .sheet-tab[aria-selected="true"]').getBoundingClientRect();
        return { topGap: active.top - bar.top, bottomGap: bar.bottom - active.bottom };
      });
      assert.ok(tabHang.topGap <= 1 && tabHang.bottomGap >= 3, `active sheet tab hangs from the grid ${JSON.stringify(tabHang)}`);

      // Switch to Presentations via XLS42's app-logo button, and open a Markdown file across apps via Open File… button.
      await tab.click('#spreadsheets .editor-bar .app-logo-button');
      await tab.waitForSelector('#drawer[open]');
      await tab.click('#drawer .drawer-app[data-app="presentations"]');
      await tab.waitForURL(/\/presentations\/$/);
      await tab.click('#presentations .home-new');
      await tab.waitForSelector('#presentations .editor:not([hidden]) .slide-svg-host svg');
      const [chooser] = await Promise.all([
        tab.waitForEvent('filechooser'),
        tab.click('#presentations .editor-bar .open-file-button'),
      ]);
      await chooser.setFiles(join(fixtures, 'sample.md'));
      await tab.waitForURL(/\/documents\/$/);
      await driver(tab).opened('documents', 'sample.md');
    } finally {
      await tab.context().close();
    }
  });

  await step('settings popover (arrowed, from the gear of the start window): theme System/Light/Dark, 20 languages, About with the engine version', async () => {
    await page.click('#documents .home-side .settings-button');
    const pop = page.locator('dialog.settings-popover[open]');
    await pop.waitFor();
    // An arrowed popover beside its button, not a modal sheet: the page behind stays usable.
    assert.equal(await pop.evaluate((d) => d.matches(':modal')), false);
    assert.ok(await pop.evaluate((d) => d.classList.contains('attached-popover') && ['below', 'above'].includes(d.dataset.side)), 'placed with an arrow toward the gear');
    assert.deepEqual(await pop.locator('[role="radio"]').evaluateAll((b) => b.map((x) => x.getAttribute('aria-label'))), ['System', 'Light', 'Dark']);
    assert.equal(await pop.locator('select.settings-language option').count(), 20);
    assert.equal(await pop.locator('select.settings-language').inputValue(), 'en');
    await shoot(page, '03-settings');
    await pop.locator('.settings-about').click();
    await page.waitForSelector('#about[open]');
    assert.match(await page.textContent('#about-version'), /\d+\.\d+\.\d+/);
    await page.keyboard.press('Escape');
    await page.waitForSelector('#about', { state: 'hidden' });
    await page.locator('dialog.settings-popover').waitFor({ state: 'detached', timeout: 2000 });
  });

  await step('Documents: Markdown in Continuous; Download keeps the original; Save As ▸ DOCX/ODT/RTF/Markdown/HTML', async () => {
    await open('documents', 'sample.md');
    await opened('documents', 'sample.md');
    // The document is drawn by the engine on an editable surface: Markdown's Continuous view follows the window.
    await page.waitForFunction(() => document.querySelector('#documents .doc-page[contenteditable="true"]')?.textContent
      .includes('Quarterly notes'));
    assert.ok((await page.locator('#documents .doc-page').boundingBox()).width > 1000, 'Continuous: the window\'s width, not A4');
    assert.deepEqual(await page.$$eval('#documents .doc-status .doc-view-switch button', (bs) => bs.map((b) => b.getAttribute('aria-label'))),
      ['Continuous', 'Text']);
    await clearOf(page, '#documents .assistant-launcher', '#documents .doc-status');
    // Links in the document cannot navigate away from the page.
    assert.equal(await page.evaluate(() => {
      const link = document.querySelector('#documents .doc-page a');
      return `${getComputedStyle(link).pointerEvents} ${link.hasAttribute('href')}`;
    }), 'none false');
    assert.deepEqual(await page.locator('#documents .menubar-item').allTextContents(), ['File', 'Edit', 'View', 'Insert', 'Format', 'Help']);
    await shoot(page, '04-document');
    const original = await downloadBytes(() => fileSave(page, 'documents'));
    assert.equal(original.name, 'sample.md');
    assert.deepEqual(original.bytes, readFileSync(join(fixtures, 'sample.md')), 'Download gives back the file as opened');
    // No Download as ▸ or Export: Save As… offers every format DOC42 writes here, the current one chosen.
    await page.click('#documents .menubar-item:text-is("File")');
    const fileItems = await page.locator('.menu .menu-item .menu-label').allTextContents();
    assert.ok(fileItems.includes('Save As…') && !fileItems.some((l) => /Download as|Export/.test(l)), fileItems.join(', '));
    await shoot(page, '05-file-menu');
    await page.locator('.menu .menu-item:has(.menu-label:text-is("Save As…"))').click();
    await page.waitForSelector('dialog.save-as-dialog[open]');
    assert.deepEqual(await page.$$eval('dialog.save-as-dialog option', (os) => os.map((o) => o.value)), ['docx', 'odt', 'rtf', 'epub', 'md', 'html', 'txt', 'pdf']);
    assert.equal(await page.inputValue('dialog.save-as-dialog select'), 'md');
    await page.click('dialog.save-as-dialog button:text-is("Cancel")');
    // Each conversion becomes the open file; the Markdown file is opened again for the next one.
    const again = async () => { await open('documents', 'sample.md'); await opened('documents', 'sample.md'); };
    const docx = await saveAs('documents', 'docx');
    assert.equal(docx.name, 'sample.docx');
    assert.equal(docx.bytes.subarray(0, 2).toString(), 'PK');
    await page.waitForSelector('#snackbar:has-text("Saved sample.docx")');
    await opened('documents', 'sample.docx');
    await again();
    const odt = await saveAs('documents', 'odt');
    assert.equal(odt.name, 'sample.odt');
    assert.equal(odt.bytes.subarray(0, 2).toString(), 'PK');
    assert.match(odt.bytes.toString('latin1'), /application\/vnd\.oasis\.opendocument\.text/);
    await opened('documents', 'sample.odt');
    await again();
    const rtf = await saveAs('documents', 'rtf');
    assert.equal(rtf.name, 'sample.rtf');
    assert.match(rtf.bytes.toString(), /^\{\\rtf/);
    await opened('documents', 'sample.rtf');
    await again();
    const md = await saveAs('documents', 'md');
    assert.equal(md.name, 'sample.md');
    assert.match(md.bytes.toString(), /Quarterly notes/);
    const html = await saveAs('documents', 'html');
    assert.equal(html.name, 'sample.html');
    assert.match(html.bytes.toString(), /<h1[^>]*>(<[^>]+>)*Quarterly notes</);
    await opened('documents', 'sample.html');
    await again();
  });

  await step('one snackbar at the bottom start: the next message replaces the previous one', async () => {
    // Self-contained (runs alone in the shell area): two saves in a fresh tab, only the second message stays.
    const tab = await newPage();
    try {
      await tab.goto(app + 'en/documents/');
      await ready(tab);
      const doc = driver(tab);
      await doc.open('documents', 'snack.txt', Buffer.from('Snackbar check'));
      await doc.opened('documents', 'snack.txt');
      assert.equal((await doc.saveAs('documents', 'md')).name, 'snack.md');
      await tab.waitForSelector('#snackbar:has-text("Saved snack.md")');
      await doc.opened('documents', 'snack.md');
      assert.equal((await doc.saveAs('documents', 'html')).name, 'snack.html');
      await tab.waitForSelector('#snackbar:has-text("Saved snack.html")');
      assert.equal(await tab.locator('#snackbar .snack-text').count(), 1);
      assert.equal(await tab.locator('#snackbar:has-text("Saved snack.md")').count(), 0);
      assert.equal(await tab.locator('.toast, .toasts').count(), 0);
      const box = await tab.locator('#snackbar').boundingBox();
      assert.ok(box.x < 60 && box.y + box.height > 820, `bottom-left ${JSON.stringify(box)}`);
    } finally {
      await tab.close();
    }
  });

  await step('Search editor commands by keyboard, cancel a rename and download with the original name', async () => {
    const tab = await newPage();
    try {
      await tab.goto(app + 'en/documents/');
      await ready(tab);
      const doc = driver(tab);
      await doc.open('documents', 'original.txt', Buffer.from('Hello'));
      await doc.opened('documents', 'original.txt');
      const trigger = tab.getByRole('button', { name: 'Find a command', exact: true });
      await trigger.click();
      const query = tab.getByRole('searchbox', { name: 'Find a command' });
      await query.fill('no-such-command');
      await tab.getByText('No matches', { exact: true }).waitFor();
      await query.press('Escape');
      await tab.waitForFunction(() => document.activeElement?.matches('#documents .find-command'));
      const keys = await trigger.getAttribute('aria-keyshortcuts');
      await tab.keyboard.press(keys);
      await query.fill('rename');
      await query.press('ArrowDown');
      await tab.keyboard.press('Enter');
      const name = tab.locator('#documents .file-name');
      await name.fill('draft');
      await name.press('Escape');
      assert.equal(await name.inputValue(), 'original');
      const saved = await doc.downloadBytes(() => fileSave(tab, 'documents'));
      assert.equal(saved.name, 'original.txt');
    } finally { await tab.context().close(); }
  });

  await step('Documents: statistics dialog, rename for downloads, print shows just the page, keyboard menus', async () => {
    const words = Number((await page.textContent('#documents .doc-status button[aria-label="Document statistics"]')).match(/\d+/)[0]);
    assert.ok(words > 10);
    await page.click('#documents .doc-status button[aria-label="Document statistics"]');
    await page.waitForSelector('#stats[open]');
    const stats = Object.fromEntries(await page.$$eval('#stats-list dt', (dts) => dts.map((dt) => [dt.textContent, dt.nextElementSibling.textContent])));
    assert.equal(Number(stats.Words), words);
    assert.ok(Number(stats.Characters.replace(/\D/g, '')) > words);
    assert.ok(Number(stats.Paragraphs) >= 4);
    assert.equal(stats.Format, 'MD');
    await shoot(page, '06-statistics');
    await page.click('#stats button[data-close]');
    await page.waitForSelector('#stats', { state: 'hidden' });

    await menu('documents', ['File', 'Rename']);
    assert.equal(await page.evaluate(() => document.activeElement.className), 'file-name');
    await page.keyboard.type('Quarterly notes');
    await page.keyboard.press('Enter');
    assert.equal((await saveAs('documents', 'docx')).name, 'Quarterly notes.docx');
    await opened('documents', 'Quarterly notes.docx');
    await open('documents', 'sample.md');
    await opened('documents', 'sample.md');

    // Print: the page's own content goes to #print-root; print CSS hides the app.
    await page.evaluate(() => {
      window.print = () => {
        const host = document.querySelector('#print-root .print-document');
        window.__printed = { text: host?.shadowRoot?.textContent ?? '', printing: document.documentElement.classList.contains('printing') };
      };
    });
    await menu('documents', ['File', 'Print']);
    const printed = await page.evaluate(() => window.__printed);
    assert.ok(printed.printing && printed.text.includes('Quarterly notes') && printed.text.includes('Hire two engineers'), JSON.stringify(printed));
    await page.emulateMedia({ media: 'print' });
    assert.equal(await page.evaluate(() => getComputedStyle(document.getElementById('app')).display), 'none');
    assert.equal(await page.evaluate(() => getComputedStyle(document.getElementById('print-root')).display), 'block');
    await page.emulateMedia({ media: 'screen' });
    await page.evaluate(() => window.dispatchEvent(new Event('afterprint')));
    assert.equal(await page.locator('#print-root > *').count(), 0);

    // Zoom from the status bar scales the text (Continuous keeps the window's width, so the heading is measured).
    const heading = '#documents .doc-page h1';
    const before = (await page.locator(heading).boundingBox()).height;
    // The status bar zoom is −, slider, +, percentage (no menu): two steps up from 100% reach 150%.
    await page.click('#documents .doc-status .status-zoom .zoom-in');
    await page.click('#documents .doc-status .status-zoom .zoom-in');
    assert.equal(await page.textContent('#documents .doc-status .zoom-label'), '150%');
    const after = (await page.locator(heading).boundingBox()).height;
    assert.ok(Math.abs(after / before - 1.5) < 0.05, `zoom ${before} → ${after}`);
    assert.ok((await page.locator('#documents .doc-page').boundingBox()).width <= 1440, 'Continuous still fits the window');
    await menu('documents', ['View', 'Actual size']);

    // Keyboard: ArrowDown opens File with its first item, ArrowRight moves to Edit, Escape returns to the bar.
    // File: New, From Template… (DOC42 has templates now), Open…, Open Recent ▸ (files opened before), then Save and
    // Save As… (the Mac's order).
    await page.focus('#documents .menubar-item:text-is("File")');
    await page.keyboard.press('ArrowDown');
    assert.equal(await page.evaluate(() => document.activeElement.querySelector('.menu-label')?.textContent), 'New');
    await page.keyboard.press('ArrowDown');
    assert.equal(await page.evaluate(() => document.activeElement.querySelector('.menu-label')?.textContent), 'From Template…');
    await page.keyboard.press('ArrowDown');
    assert.equal(await page.evaluate(() => document.activeElement.querySelector('.menu-label')?.textContent), 'Open…');
    await page.keyboard.press('ArrowDown');
    assert.equal(await page.evaluate(() => document.activeElement.querySelector('.menu-label')?.textContent), 'Open Recent');
    await page.keyboard.press('ArrowDown');
    // These tests hide the File System Access API (as in Safari and Firefox), so Save is worded "Download".
    assert.equal(await page.evaluate(() => document.activeElement.querySelector('.menu-label')?.textContent), 'Download');
    await page.keyboard.press('ArrowDown');
    assert.equal(await page.evaluate(() => document.activeElement.querySelector('.menu-label')?.textContent), 'Save As…');
    assert.equal(await page.locator('.menu').count(), 1);
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.menu').count(), 0);
    assert.equal(await page.evaluate(() => document.activeElement.textContent), 'File', 'focus back on the menu bar');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Enter');
    assert.equal(await page.getAttribute('.menu', 'aria-label'), 'Edit');
    await page.keyboard.press('ArrowRight');
    assert.equal(await page.getAttribute('.menu', 'aria-label'), 'View', 'ArrowRight in an open menu moves to the next menu');
    await page.keyboard.press('Escape');
  });

  await step('DOCX → ODT asks before dropping package parts; recent files reopen from memory and from the list', async () => {
    await open('documents', 'sample.docx', (await saveAs('documents', 'docx')).bytes);
    await opened('documents', 'sample.docx');
    await menu('documents', ['File', 'Save As…']);
    await page.selectOption('dialog.save-as-dialog select', 'odt');
    await page.click('dialog.save-as-dialog button[type="submit"]');
    await page.waitForSelector('#confirm[open]');
    assert.match(await page.textContent('#confirm-text'), /package parts/);
    const [odt] = await Promise.all([page.waitForEvent('download'), page.click('#confirm-ok')]);
    assert.equal(readFileSync(await odt.path()).subarray(0, 2).toString(), 'PK');
    await opened('documents', 'sample.odt');
    // File ▸ Close: the start window's recent list with both files, search, reopening from memory.
    await menu('documents', ['File', 'Close']);
    await page.waitForSelector('#documents .home:not([hidden])');
    // Files saved in another format join Recent (Save As converts, as on the Mac); a name saved again replaces its entry.
    assert.deepEqual(await page.locator('#documents .recent-row .name').allTextContents(),
      ['sample.odt', 'sample.docx', 'sample.md', 'Quarterly notes.docx', 'sample.html', 'sample.rtf']);
    await page.fill('#documents .search-field input', '.md');
    assert.deepEqual(await page.locator('#documents .recent-row .name').allTextContents(), ['sample.md']);
    await page.fill('#documents .search-field input', 'nothing-like-this');
    await page.waitForSelector('#documents .recent-empty:has-text("No recent files match")');
    await page.fill('#documents .search-field input', '');
    await shoot(page, '20-documents-recent');
    await page.click('#documents .recent-row:has-text("sample.md") .recent-open');
    await opened('documents', 'sample.md');
    await menu('documents', ['File', 'Close']);
    // After a reload the browser still has a private copy of each file (no File System Access in these tests, as in
    // Safari and Firefox): the card says so and the file reopens without asking for it again.
    await page.reload();
    await ready(page);
    assert.deepEqual(await page.locator('#documents .recent-row .name').allTextContents(),
      ['sample.md', 'sample.odt', 'sample.docx', 'Quarterly notes.docx', 'sample.html', 'sample.rtf']);
    assert.match(await page.textContent('#documents .recent-row:has-text("sample.md") .recent-meta'), / · Kept in this browser$/);
    await page.click('#documents .recent-row:has-text("sample.md") .recent-open');
    await opened('documents', 'sample.md');
    await menu('documents', ['File', 'Close']);
    await page.click('#documents .recent-row:has-text("sample.docx") .recent-more');
    await page.click('.menu .menu-item:has-text("Remove from list")');
    assert.deepEqual(await page.locator('#documents .recent-row .name').allTextContents(),
      ['sample.md', 'sample.odt', 'Quarterly notes.docx', 'sample.html', 'sample.rtf']);
  });

  await step('Spreadsheets: CSV in a full grid, selection drives the formula bar, headers and sum; conversions', async () => {
    await go('spreadsheets');
    await open('spreadsheets', 'sample.csv');
    await opened('spreadsheets', 'sample.csv');
    await page.waitForSelector('#spreadsheets .grid td:text-is("12")');
    assert.equal(await page.textContent('#spreadsheets .grid thead th:nth-child(2)'), 'A');
    assert.ok(await page.locator('#spreadsheets .grid td.num').count() > 0, 'numbers are right-aligned');
    assert.deepEqual(await page.locator('#spreadsheets .menubar-item').allTextContents(),
      ['File', 'Edit', 'View', 'Insert', 'Format', 'Data', 'Sheet', 'Help']);
    await page.locator('#spreadsheets .grid td:text-is("12")').click();
    assert.equal(await page.textContent('#spreadsheets .namebox'), 'C5');
    // The cell shows the calculated value; the formula bar shows (and edits) the formula behind it.
    assert.equal(await page.textContent('#spreadsheets td[data-ref="C5"]'), '12');
    assert.equal(await page.textContent('#spreadsheets .valuebox'), '=SUM(C2:C4)*B3+B2');
    assert.deepEqual(await page.locator('#spreadsheets .grid th.hl').allTextContents(), ['C', '5'], 'row and column headers highlighted');
    // Keyboard and range selection: the status chip sums the numbers.
    await page.keyboard.press('ArrowUp');
    assert.equal(await page.textContent('#spreadsheets .namebox'), 'C4');
    assert.equal(await page.textContent('#spreadsheets .valuebox'), '2.5');
    await page.click('#spreadsheets td[data-ref="B2"]');
    await page.click('#spreadsheets td[data-ref="C4"]', { modifiers: ['Shift'] });
    assert.equal(await page.textContent('#spreadsheets .namebox'), 'B2:C4');
    assert.equal(await page.textContent('#spreadsheets .status-chip'), 'Sum: 16 · Count: 6');
    assert.equal(await page.locator('#spreadsheets .grid td.in-range').count(), 6);
    // Full-bleed grid: the whole width beside the inspector.
    const gridWidth = (await page.locator('#spreadsheets .grid-scroll').boundingBox()).width;
    const inspectorWidth = (await page.locator('#spreadsheets .workspace-inspector').boundingBox())?.width ?? 0;
    assert.ok(gridWidth >= 1440 - inspectorWidth - 2 && gridWidth > 1100, `full-width grid (${gridWidth} px)`);
    assert.equal(await page.locator('#spreadsheets .sheet-tab').count(), 1);
    const xlsx = await downloadAs('spreadsheets', 'Microsoft Excel');
    assert.equal(xlsx.name, 'sample.xlsx');
    assert.equal(xlsx.bytes.subarray(0, 2).toString(), 'PK');
    const ods = await downloadAs('spreadsheets', 'OpenDocument spreadsheet');
    assert.equal(ods.name, 'sample.ods');
    assert.match(ods.bytes.toString('latin1'), /application\/vnd\.oasis\.opendocument\.spreadsheet/);
    const csv = await downloadAs('spreadsheets', 'CSV');
    assert.match(csv.bytes.toString(), /Tea/);
    // PDF: the sheet laid out by the engine as XLS42 prints it, with calculated values; a copy (the file stays open).
    const sheetPdf = await downloadAs('spreadsheets', 'PDF');
    assert.equal(sheetPdf.name, 'sample.pdf');
    const sheetText = (await pdfText(sheetPdf.bytes)).join('\n');
    assert.ok(/Tea/.test(sheetText) && /\b12\b/.test(sheetText), sheetText);
    assert.equal(await page.textContent('#spreadsheets .format-badge'), '.csv');
    await open('spreadsheets', 'sample.xlsx', xlsx.bytes);
    await opened('spreadsheets', 'sample.xlsx');
    await page.waitForSelector('#spreadsheets .grid td:text-is("12")');
    const values = await downloadAs('spreadsheets', 'Sheet values as CSV');
    assert.equal(values.name, 'sample - Sheet1.csv');
    assert.match(values.bytes.toString(), /12/);
  });

  await step('Spreadsheets: sheet tabs at the bottom, the Sheet menu and the all-sheets list switch sheets; print', async () => {
    await open('spreadsheets', 'sheets.xlsx');
    await opened('spreadsheets', 'sheets.xlsx');
    assert.deepEqual(await page.locator('#spreadsheets .sheet-tab').allTextContents(), ['November', 'October']);
    await page.waitForSelector('#spreadsheets .grid td:text-is("1000")');
    await page.click('#spreadsheets .grid td:text-is("1000")');
    assert.equal(await page.textContent('#spreadsheets .namebox'), 'C5');
    await shoot(page, '07-spreadsheet');
    await page.click('#spreadsheets .sheet-tab:text-is("October")');
    await page.waitForSelector('#spreadsheets .grid td:text-is("North")');
    assert.equal(await page.getAttribute('#spreadsheets .sheet-tab:text-is("October")', 'aria-selected'), 'true');
    assert.equal(await page.textContent('#spreadsheets .namebox'), 'A1');
    await menu('spreadsheets', ['Sheet', 'Next sheet']);
    await page.waitForSelector('#spreadsheets .grid td:text-is("Tea")');
    await page.click('#spreadsheets .sheet-bar button[aria-label="All sheets"]');
    await page.click('.menu .menu-item:has-text("October")');
    await page.waitForSelector('#spreadsheets .grid td:text-is("South")');
    const values = await downloadAs('spreadsheets', 'Sheet values as CSV');
    assert.equal(values.name, 'sheets - October.csv');
    assert.match(values.bytes.toString(), /North,120/);
    // PDF prints the sheet on screen; "PDF — All sheets" prints the workbook.
    const shownPdf = (await pdfText((await downloadAs('spreadsheets', 'PDF')).bytes)).join('\n');
    const allPdf = (await pdfText((await downloadAs('spreadsheets', 'PDF — All sheets')).bytes)).join('\n');
    assert.ok(/North/.test(shownPdf) && !/\b1000\b/.test(shownPdf), `shown sheet only: ${shownPdf}`);
    assert.ok(/North/.test(allPdf) && /\b1000\b/.test(allPdf), `every sheet: ${allPdf}`);
    // The snackbar reporting the download stays above the sheet-tab bar (all-sheets button and first tab).
    await page.waitForSelector('#snackbar:not([hidden])');
    await clearOf(page, '#snackbar', '#spreadsheets .sheet-bar');
    await shoot(page, '07-spreadsheet-snackbar');
    await page.evaluate(() => (window.print = () => (window.__printed = document.querySelector('#print-root .print-sheet-page')?.textContent ?? '')));
    await menu('spreadsheets', ['File', 'Print']); // printing is in the File menu (the strip has no Print tool)
    await page.waitForFunction(() => typeof window.__printed === 'string' && window.__printed.includes('North120'));
    await page.evaluate(() => window.dispatchEvent(new Event('afterprint')));
  });

  await step('a file opened in the wrong app goes to its own (CSV from Documents → Spreadsheets)', async () => {
    await go('documents');
    await open('documents', 'sample.csv');
    await page.waitForURL(/\/spreadsheets\/$/);
    await opened('spreadsheets', 'sample.csv');
  });

  await step('Documents: a blank document — typing, Enter, heading, bold, list, Undo/Redo, Edited/Saved, DOCX reopened', async () => {
    await go('documents');
    await page.click('#documents .home-new');
    await page.waitForSelector('#documents .doc-page[contenteditable="true"]');
    assert.equal(await page.inputValue('#documents .file-name'), 'Untitled document');
    assert.equal(await page.textContent('#documents .format-badge'), '.docx');
    assert.equal(await page.locator('#documents .save-state:not([hidden])').count(), 0, 'no Edited/Saved state before an edit');
    assert.ok(await page.locator('#documents .bar-tools button[aria-label^="Undo"]').isDisabled());
    const paragraphs = () => page.$$eval('#documents .doc-page [data-para]', (ps) => ps.map((p) => p.textContent));
    const settle = (texts) => page.waitForFunction((texts) => JSON.stringify([...document.querySelectorAll('#documents .doc-page [data-para]')]
      .map((p) => p.textContent)) === JSON.stringify(texts), texts);
    await page.click('#documents .doc-page');
    await page.keyboard.type('Quarterly plan');
    await page.keyboard.press('Enter');
    await page.keyboard.type('We grow fast this year.');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Hire people');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Ship the web app');
    await settle(['Quarterly plan', 'We grow fast this year.', 'Hire people', 'Ship the web app']);
    await page.waitForSelector('#documents .save-state:text-is("Edited")');
    // Backspace and typing go through the engine too.
    await page.keyboard.press('Backspace');
    await page.keyboard.type('p!');
    await settle(['Quarterly plan', 'We grow fast this year.', 'Hire people', 'Ship the web app!']);
    // Heading 1 from the style menu on the first paragraph.
    await page.click('#documents .doc-page [data-para] >> nth=0');
    await page.click('#documents .style-button');
    await page.click('.menu .menu-item:has-text("Heading 1")');
    await page.waitForSelector('#documents .doc-page h1:has(span:text-is("Quarterly plan"))');
    assert.equal(await page.textContent('#documents .style-label'), 'Heading 1');
    // Bold on a selected word with the keyboard shortcut.
    const selectText = (needle) => page.evaluate((needle) => {
      const walker = document.createTreeWalker(document.querySelector('#documents .doc-page'), NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        const at = node.data.indexOf(needle);
        if (at >= 0) return document.getSelection().setBaseAndExtent(node, at, node, at + needle.length);
      }
      throw new Error(`no ${needle}`);
    }, needle);
    await selectText('fast');
    await page.keyboard.press('ControlOrMeta+b');
    await page.waitForFunction(() => [...document.querySelectorAll('#documents .doc-page span')]
      .some((s) => s.textContent === 'fast' && s.style.fontWeight === '700'));
    assert.equal(await page.getAttribute('#documents .toolbar button[aria-label^="Bold"]', 'aria-pressed'), 'true');
    // A bulleted list over the last two paragraphs from the toolbar.
    await page.evaluate(() => {
      const ps = document.querySelectorAll('#documents .doc-page [data-para]');
      document.getSelection().setBaseAndExtent(ps[2].firstChild.firstChild, 0, ps[3].firstChild.firstChild, 4);
    });
    await page.click('#documents .toolbar button[aria-label="Bulleted list"]');
    await page.waitForFunction(() => document.querySelectorAll('#documents .doc-page ul > li').length === 2);
    await shoot(page, '22-document-editing');
    // Undo and Redo: each action is one step.
    await page.click('#documents .bar-tools button[aria-label^="Undo"]');
    await page.waitForFunction(() => document.querySelectorAll('#documents .doc-page ul > li').length === 0);
    await page.click('#documents .doc-page [data-para] >> nth=1');
    await page.keyboard.press('ControlOrMeta+z');
    await page.waitForFunction(() => ![...document.querySelectorAll('#documents .doc-page span')].some((s) => s.style.fontWeight === '700'));
    await menu('documents', ['Edit', 'Redo']);
    await page.waitForFunction(() => [...document.querySelectorAll('#documents .doc-page span')].some((s) => s.textContent === 'fast' && s.style.fontWeight === '700'));
    await page.click('#documents .doc-page [data-para] >> nth=1');
    await page.keyboard.press(process.platform === 'darwin' ? 'Meta+Shift+z' : 'Control+y');
    await page.waitForFunction(() => document.querySelectorAll('#documents .doc-page ul > li').length === 2);
    // Download saves the edited document; the state turns to Saved.
    const saved = await downloadBytes(() => fileSave(page, 'documents'));
    assert.equal(saved.name, 'Untitled document.docx');
    assert.equal(saved.bytes.subarray(0, 2).toString(), 'PK');
    await page.waitForSelector('#documents .save-state:text-is("Saved")');
    // Reopened through the engine: text, heading, bold and list survived.
    await open('documents', 'plan.docx', saved.bytes);
    await opened('documents', 'plan.docx');
    await page.waitForSelector('#documents .doc-page h1:has(span:text-is("Quarterly plan"))');
    assert.deepEqual(await paragraphs(), ['Quarterly plan', 'We grow fast this year.', 'Hire people', 'Ship the web app!']);
    assert.ok(await page.evaluate(() => [...document.querySelectorAll('#documents .doc-page span')]
      .some((s) => s.textContent === 'fast' && s.style.fontWeight === '700')), 'bold kept');
    assert.deepEqual(await page.locator('#documents .doc-page ul > li').allTextContents(), ['Hire people', 'Ship the web app!']);
    // A Word file keeps Word package parts that only DOCX can hold: HTML asks before leaving them out.
    const [download] = await Promise.all([page.waitForEvent('download'), (async () => {
      await menu('documents', ['File', 'Save As…']);
      await page.selectOption('dialog.save-as-dialog select', 'html');
      assert.equal(await page.textContent('dialog.save-as-dialog .save-as-loss'), 'HTML does not keep page setup, headers or footers.');
      await page.click('dialog.save-as-dialog button[type="submit"]');
      await page.waitForSelector('#confirm[open]');
      assert.match(await page.textContent('#confirm-text'), /package parts/);
      await page.click('#confirm-ok');
    })()]);
    assert.match(readFileSync(await download.path()).toString(), /<h1[^>]*>(<[^>]+>)*Quarterly plan/);
    // Saved as HTML, the window now holds plan.html; the Word file is opened again for the next checks.
    await opened('documents', 'plan.html');
    await open('documents', 'plan.docx', saved.bytes);
    await opened('documents', 'plan.docx');
    await page.waitForSelector('#documents .doc-page h1:has(span:text-is("Quarterly plan"))');
    // Changes that were not downloaded: closing asks first; Undo back to the downloaded state needs no question.
    await page.click('#documents .doc-page [data-para] >> nth=1');
    await page.keyboard.press('End');
    await page.keyboard.type(' Really.');
    await page.waitForSelector('#documents .save-state:text-is("Edited")');
    await menu('documents', ['File', 'Close']);
    await page.waitForSelector('#confirm[open]');
    assert.match(await page.textContent('#confirm-text'), /plan\.docx.*not saved/);
    await page.click('#confirm-cancel');
    assert.ok(await page.locator('#documents .editor').isVisible(), 'still open');
    await page.click('#documents .bar-tools button[aria-label^="Undo"]');
    await page.waitForSelector('#documents .save-state:text-is("Saved")');
    await menu('documents', ['File', 'Close']);
    await page.waitForSelector('#documents .home:not([hidden])');
    assert.equal(await page.locator('#confirm[open]').count(), 0);
  });

  await step('Spreadsheets: a blank workbook — values, SUM, F2, formula bar, inserted row shifts the formula, Undo, XLSX reopened', async () => {
    await go('spreadsheets');
    await menu('spreadsheets', ['File', 'New']);
    await page.waitForFunction(() => document.querySelector('#spreadsheets .file-name')?.value === 'Untitled spreadsheet');
    assert.equal(await page.textContent('#spreadsheets .format-badge'), '.xlsx');
    const cellText = (ref) => page.textContent(`#spreadsheets td[data-ref="${ref}"]`);
    const settled = (ref, text) => page.waitForSelector(`#spreadsheets td[data-ref="${ref}"]:text-is("${text}")`);
    await page.click('#spreadsheets td[data-ref="A1"]');
    for (const value of ['10', '20', '30', '=SUM(A1:A3)']) {
      await page.keyboard.type(value);
      await page.keyboard.press('Enter');
    }
    await settled('A4', '60');
    assert.equal(await page.textContent('#spreadsheets .namebox'), 'A5', 'Enter moves down');
    await page.click('#spreadsheets td[data-ref="A4"]');
    assert.equal(await page.textContent('#spreadsheets .valuebox'), '=SUM(A1:A3)', 'the formula bar shows the formula');
    // Insert a row above row 2: the formula moves to A5 and its range grows.
    await page.click('#spreadsheets td[data-ref="A2"]');
    await page.click('#spreadsheets .toolbar button[aria-label="Row above"]');
    await settled('A5', '60');
    assert.equal(await cellText('A2'), '');
    await page.click('#spreadsheets td[data-ref="A5"]');
    assert.equal(await page.textContent('#spreadsheets .valuebox'), '=SUM(A1:A4)');
    await page.click('#spreadsheets td[data-ref="A2"]');
    await page.keyboard.type('5');
    await page.keyboard.press('Tab');
    await settled('A5', '65');
    assert.equal(await page.textContent('#spreadsheets .namebox'), 'B2', 'Tab moves right');
    // Undo twice: the value, then the row; Redo brings both back.
    await page.keyboard.press('ControlOrMeta+z');
    await settled('A5', '60');
    await page.keyboard.press('ControlOrMeta+z');
    await settled('A4', '60');
    await page.click('#spreadsheets td[data-ref="A4"]');
    assert.equal(await page.textContent('#spreadsheets .valuebox'), '=SUM(A1:A3)');
    await page.click('#spreadsheets .bar-tools button[aria-label^="Redo"]');
    await page.click('#spreadsheets .bar-tools button[aria-label^="Redo"]');
    await settled('A5', '65');
    // F2 edits the input in place; Delete clears; the formula bar edits the active cell.
    await page.click('#spreadsheets td[data-ref="A1"]');
    await page.keyboard.press('F2');
    await page.keyboard.type('0');
    await page.keyboard.press('Enter');
    await settled('A5', '155');
    await page.click('#spreadsheets td[data-ref="A2"]');
    await page.keyboard.press('Delete');
    await settled('A5', '150');
    await page.click('#spreadsheets td[data-ref="A3"]');
    await page.click('#spreadsheets .valuebox');
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('25');
    await page.keyboard.press('Enter');
    await settled('A5', '155');
    // Bold and the currency format of the interface language (English: dollars).
    await page.click('#spreadsheets td[data-ref="A1"]');
    await page.keyboard.press('ControlOrMeta+b');
    await page.waitForSelector('#spreadsheets td[data-ref="A1"].b');
    await page.click('#spreadsheets td[data-ref="A5"]');
    await page.click('#spreadsheets .toolbar button[aria-label="Currency"]');
    await settled('A5', '$155.00');
    await page.waitForSelector('#spreadsheets .save-state:text-is("Edited")');
    await shoot(page, '23-spreadsheet-editing');
    const saved = await downloadBytes(() => fileSave(page, 'spreadsheets'));
    assert.equal(saved.name, 'Untitled spreadsheet.xlsx');
    await page.waitForSelector('#spreadsheets .save-state:text-is("Saved")');
    // Reopened through the engine: values, formula, format and bold.
    await open('spreadsheets', 'budget.xlsx', saved.bytes);
    await opened('spreadsheets', 'budget.xlsx');
    await settled('A5', '$155.00');
    assert.deepEqual(await Promise.all(['A1', 'A2', 'A3', 'A4'].map(cellText)), ['100', '', '25', '30']);
    await page.click('#spreadsheets td[data-ref="A5"]');
    assert.equal(await page.textContent('#spreadsheets .valuebox'), '=SUM(A1:A4)');
    assert.equal(await page.locator('#spreadsheets td[data-ref="A1"].b').count(), 1);
    const csv = await downloadAs('spreadsheets', 'Sheet values as CSV');
    assert.match(csv.bytes.toString(), /\$155\.00/);
  });

  await step('Spreadsheets: save an active cell or formula, commit on focus change, cancel with Escape', async () => {
    await open('spreadsheets', 'input.csv', Buffer.from('old,4\n'));
    await opened('spreadsheets', 'input.csv');
    const a1 = page.locator('#spreadsheets td[data-ref="A1"]');
    const b1 = page.locator('#spreadsheets td[data-ref="B1"]');
    const formula = page.locator('#spreadsheets .valuebox');
    const save = () => downloadBytes(() => page.keyboard.press('ControlOrMeta+s'));
    await a1.click();
    await page.keyboard.type('updated');
    const fromCell = await save();
    assert.match(fromCell.bytes.toString(), /^updated,4/);
    await formula.fill('=B1*2');
    const fromFormula = await save();
    await open('spreadsheets', 'reopened.csv', fromFormula.bytes);
    await opened('spreadsheets', 'reopened.csv');
    assert.equal(await a1.textContent(), '8');
    assert.equal(await formula.textContent(), '=B1*2');
    await formula.fill('clicked away');
    await b1.click();
    assert.equal(await formula.textContent(), '4');
    await page.waitForSelector('#spreadsheets td[data-ref="A1"]:text-is("clicked away")');
    await formula.fill('cancel formula');
    await page.keyboard.press('Escape');
    await page.keyboard.type('cancel in cell');
    assert.equal(await b1.locator('.cell-editor').inputValue(), 'cancel in cell');
    await page.keyboard.press('Escape');
    const afterCancel = await save();
    assert.match(afterCancel.bytes.toString(), /^clicked away,4/);

    // An unfinished in-cell formula uses the click to insert a reference and keeps its original cell active.
    await a1.click();
    await page.keyboard.type('=');
    await b1.click();
    assert.equal(await a1.locator('.cell-editor').inputValue(), '=B1');
    // The cell editor matches the cell height (no min-height: 40px leak) and hides the fill handle while editing.
    const editorGeo = await page.evaluate(() => {
      const td = document.querySelector('#spreadsheets td[data-ref="A1"]');
      const input = td?.querySelector('.cell-editor');
      const handle = document.querySelector('#spreadsheets .fill-handle');
      const tr = td?.getBoundingClientRect();
      const ir = input?.getBoundingClientRect();
      return { tdH: tr?.height, inputH: ir?.height, handleHidden: handle?.hidden };
    });
    assert.ok(Math.abs(editorGeo.inputH - editorGeo.tdH) <= 1, `cell editor matches cell height ${JSON.stringify(editorGeo)}`);
    assert.equal(editorGeo.handleHidden, true, 'fill handle hides while editing a cell');
    assert.equal(await page.textContent('#spreadsheets .namebox'), 'A1');
    assert.equal(await page.locator('#spreadsheets .ref-box').count(), 1, 'referenced cell is boxed on the grid');
    await page.keyboard.type('+SUM(');
    await page.locator('#spreadsheets th[data-row="1"]').click();
    assert.equal(await a1.locator('.cell-editor').inputValue(), '=B1+SUM(2:2');
    // Live in-cell formula mirror highlights each reference token in its own colour matching the grid boxes.
    const liveRefs = await a1.locator('.cell-editor-mirror .formula-ref').evaluateAll((nodes) =>
      nodes.map((n) => ({ text: n.textContent, color: getComputedStyle(n).color })));
    assert.equal(liveRefs.length, 2);
    assert.deepEqual(liveRefs.map((r) => r.text), ['B1', '2:2']);
    assert.notEqual(liveRefs[0].color, liveRefs[1].color, 'distinct colours for B1 and 2:2 inside cell editor');
    assert.equal(await page.locator('#spreadsheets .ref-box.active').count(), 2);
    await page.keyboard.type(')+1');
    await page.keyboard.press('Enter');
    await page.waitForSelector('#spreadsheets td[data-ref="A1"]:text-is("5")');
    // Selecting a committed formula cell highlights its referenced cells on the grid AND colours their names in the formula bar.
    await a1.click();
    assert.equal(await a1.locator('.cell-editor').count(), 0, 'not editing');
    assert.equal(await formula.textContent(), '=B1+SUM(2:2)+1');
    const selectedBoxes = await page.locator('#spreadsheets .ref-box.selected-formula').evaluateAll((nodes) =>
      nodes.map((n) => getComputedStyle(n).borderTopColor));
    assert.equal(selectedBoxes.length, 2, 'both referenced ranges stay highlighted when the formula cell is selected');
    assert.notEqual(selectedBoxes[0], selectedBoxes[1], 'distinct border colours on the grid');
    const barHighlights = await page.evaluate(() => {
      if (typeof CSS === 'undefined' || !('highlights' in CSS)) return null;
      return [0, 1].map((i) => {
        const h = CSS.highlights.get(`xls-ref-${i}`);
        return h ? [...h].map((r) => r.toString()) : [];
      });
    });
    assert.deepEqual(barHighlights, [['B1'], ['2:2']], 'formula bar highlights B1 and 2:2 in matching colour slots');
    const barColors = await slidePixels(page, '#spreadsheets .valuebox');
    assert.ok(barColors.colors >= 4, `coloured reference tokens rendered in formula bar ${JSON.stringify(barColors)}`);
    // Selecting a plain non-formula cell clears both grid reference boxes and formula-bar highlights.
    await b1.click();
    assert.equal(await page.locator('#spreadsheets .ref-box').count(), 0);
    assert.match((await save()).bytes.toString(), /^=B1\+SUM\(2:2\)\+1,4/);

    // Formula bar point mode: typing '= ' in valuebox and clicking B1 inserts B1 instead of committing '='.
    await page.locator('#spreadsheets td[data-ref="A2"]').click();
    await formula.click();
    await page.keyboard.type('= ');
    await b1.click();
    assert.equal(await formula.textContent(), '= B1');
    await page.keyboard.press('Enter');
    await page.waitForSelector('#spreadsheets td[data-ref="A2"]:text-is("4")');
    assert.match((await save()).bytes.toString(), /^=B1\+SUM\(2:2\)\+1,4\r?\n= ?B1/);

    // The first sheet of this copy of sheets.xlsx has worksheet protection enabled.
    await open('spreadsheets', 'protected-sheet.xlsx');
    await opened('spreadsheets', 'protected-sheet.xlsx');
    assert.equal(await a1.textContent(), 'Item');
    await formula.fill('forbidden');
    await page.keyboard.press('ControlOrMeta+s');
    await page.waitForSelector('#snackbar:has-text("sheet is protected")');
    assert.equal(await a1.textContent(), 'Item');
    assert.equal(await formula.textContent(), 'Item');
    const original = await save();
    assert.deepEqual(original.bytes, readFileSync(join(fixtures, 'protected-sheet.xlsx')));
  });

  await step('Spreadsheet grid: Tab exits in both directions; an active cell uses Tab to commit', async () => {
    const grid = page.locator('#spreadsheets .grid-scroll');
    await grid.focus();
    await page.keyboard.press('Tab');
    assert.equal(await page.locator('#spreadsheets .sheet-bar').getByRole('button', { name: 'All sheets', exact: true }).evaluate(b => b === document.activeElement), true);
    await page.keyboard.press('Shift+Tab');
    assert.equal(await grid.evaluate(g => g === document.activeElement), true);
    await page.keyboard.press('Shift+Tab');
    assert.equal(await page.locator('#spreadsheets .valuebox').evaluate(b => b === document.activeElement), true);
  });

  await step('Print the complete large sheet and reopen the PDF across both screen limits', () => fullSheetPrint(page));
  await step('Print visible ranges, pictures and updated chart values from the audit workbooks', async () => {
    const tab = await newPage();
    try {
      await tab.goto(app + 'en/spreadsheets/'); await ready(tab);
      await printWorkbookLayout(tab);
    } finally { await tab.context().close(); }
  });
  await step('Pick a file during startup, fail the first engine load, retry with the picked file', () => pickBeforeEngine(browser, app));
  await step('The first document download includes all the edits typed before Save', () => checkDocumentSaveQueue(page));
  await step('Native IME commit and Undo preserve 999 unaffected document paragraphs', async () => {
    const tab = await newPage();
    try {
      await tab.goto(app + 'en/documents/');
      await ready(tab);
      await documentComposition(tab);
    } finally { await tab.context().close(); }
  });

  await step('Spreadsheets: AutoFill, functions, colours, alignment, borders, merge, wrap, sizes, freeze, find, filter, rules, chart, sheets; Undo/Redo; XLSX and ODS reopened', async () => {
    await go('spreadsheets');
    const blank = page.locator('#spreadsheets .home:not([hidden]) .home-new');
    if (await blank.count()) await blank.click();
    else await menu('spreadsheets', ['File', 'New']);
    await page.waitForFunction(() => document.querySelector('#spreadsheets .file-name')?.value === 'Untitled spreadsheet');
    const td = (ref) => `#spreadsheets td[data-ref="${ref}"]`;
    const settled = (ref, text) => page.waitForSelector(`${td(ref)}:text-is("${text}")`);
    const style = (ref, prop) => page.$eval(td(ref), (n, p) => getComputedStyle(n)[p], prop);
    const rgb = (hex) => `rgb(${[1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).join(', ')})`;
    const type = async (ref, values) => {
      await page.click(td(ref));
      for (const value of values) {
        await page.keyboard.type(value);
        await page.keyboard.press('Enter');
      }
    };
    const tabs = () => page.locator('#spreadsheets .sheet-tab').allTextContents();
    await type('A1', ['Item', 'Apple', 'Pear', 'Fig', 'Kiwi']);
    await type('B1', ['Qty', '10', '20']);
    await settled('B3', '20');
    // AutoFill: dragging the fill handle of B2:B3 to B5 continues the series (one Undo step).
    await page.click(td('B2'));
    await page.click(td('B3'), { modifiers: ['Shift'] });
    const handle = await page.locator('#spreadsheets .fill-handle').boundingBox();
    const target = await page.locator(td('B5')).boundingBox();
    await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
    await page.mouse.down();
    await page.mouse.move(target.x + 10, target.y + 10, { steps: 6 });
    await page.mouse.up();
    await settled('B5', '40');
    assert.equal(await page.textContent(td('B4')), '30');
    await page.keyboard.press('ControlOrMeta+z');
    await settled('B5', '');
    await page.keyboard.press('ControlOrMeta+Shift+z');
    await settled('B5', '40');
    // Insert ▸ Function: searchable list, signature, argument fields and the computed result before inserting.
    await page.click(td('B6'));
    await menu('spreadsheets', ['Insert', 'Insert function']);
    await page.fill('.xls-dialog input[type="search"]', 'average');
    await page.click('.xls-dialog .fn-item[data-name="AVERAGE"]');
    assert.match(await page.textContent('.xls-dialog .fn-signature'), /^AVERAGE\(number1/);
    await page.fill('.xls-dialog .fn-args input >> nth=0', 'B2:B5');
    await page.waitForSelector('.xls-dialog .fn-preview:has-text("→ 25")');
    await page.click('.xls-dialog button[type="submit"]');
    await settled('B6', '25');
    assert.equal(await page.textContent('#spreadsheets .valuebox'), '=AVERAGE(B2:B5)');
    // Typing a formula shows the argument hint; clicking a cell inserts its reference.
    await page.click(td('C2'));
    await page.keyboard.type('=ROUND(');
    await page.waitForSelector('#spreadsheets .formula-hint:not([hidden]) .current-arg:text-is("number")');
    await page.click(td('B3'));
    assert.equal(await page.inputValue('#spreadsheets .cell-editor'), '=ROUND(B3');
    await page.keyboard.type('/3,1)');
    await page.keyboard.press('Enter');
    await settled('C2', '6.7');
    // Text and fill colours, centring and all borders on the header row.
    await page.click(td('A1'));
    await page.click(td('B1'), { modifiers: ['Shift'] });
    await page.click('#spreadsheets .toolbar button[aria-label="Text colour"]');
    await page.click('.kit-palette .kit-swatch[title="#d81e35"]');
    await page.waitForFunction((sel) => getComputedStyle(document.querySelector(sel)).color === 'rgb(216, 30, 53)', td('B1'));
    await page.click('#spreadsheets .toolbar button[aria-label="Fill colour"]');
    await page.click('.kit-palette .kit-swatch[title="#fae29a"]');
    await page.waitForFunction((sel) => getComputedStyle(document.querySelector(sel)).backgroundColor === 'rgb(250, 226, 154)', td('A1'));
    await page.click('#spreadsheets .toolbar button[aria-label="Center"]');
    await page.waitForFunction((sel) => getComputedStyle(document.querySelector(sel)).textAlign === 'center', td('B1'));
    await menu('spreadsheets', ['Format', 'Borders', 'All borders']);
    await page.waitForFunction((sel) => document.querySelector(sel).style.getPropertyValue('--edges').includes('inset'), td('A1'));
    // Merge, wrap, a number format and a date.
    await type('A8', ['A long heading that wraps']);
    await page.click(td('A8'));
    await page.click(td('B8'), { modifiers: ['Shift'] });
    await menu('spreadsheets', ['Format', 'Merge cells']);
    await page.waitForFunction((sel) => document.querySelector(sel).colSpan === 2, td('A8'));
    assert.equal(await style('B8', 'display'), 'none');
    await menu('spreadsheets', ['Format', 'Wrap text']);
    await page.waitForSelector(`${td('A8')}.wrap`);
    await page.keyboard.press('ControlOrMeta+z');
    await page.waitForSelector(`${td('A8')}:not(.wrap)`);
    await page.keyboard.press('ControlOrMeta+z');
    await page.waitForFunction((sel) => document.querySelector(sel).colSpan === 1, td('A8'));
    await page.keyboard.press('ControlOrMeta+Shift+z');
    await page.keyboard.press('ControlOrMeta+Shift+z');
    await page.waitForSelector(`${td('A8')}.wrap`);
    assert.equal(await page.$eval(td('A8'), (n) => n.colSpan), 2);
    await page.click(td('B6'));
    await page.click('#spreadsheets .toolbar button[aria-label="Number formats"]');
    await page.click('.menu .menu-item:has(.menu-label:text-is("Scientific"))');
    await settled('B6', '2.50E+01');
    await type('D2', ['46000']);
    await page.click(td('D2'));
    await page.click('#spreadsheets .toolbar button[aria-label="Number formats"]');
    await page.click('.menu .menu-item:has(.menu-label:text-is("Date"))');
    await settled('D2', '12/9/2025');
    // Column width by value, row height by dragging, frozen top row.
    await page.click('#spreadsheets .grid thead th[data-col="1"]');
    assert.equal(await page.textContent('#spreadsheets .namebox'), 'B1:B40');
    await menu('spreadsheets', ['Format', 'Column width…']);
    await page.fill('.xls-dialog input[type="number"]', '160');
    await page.click('.xls-dialog button[type="submit"]');
    await page.waitForFunction(() => document.querySelectorAll('#spreadsheets .grid colgroup col')[2].style.width === '160px');
    const rowEdge = await page.locator('#spreadsheets .grid tbody th[data-row="1"] .row-resize').boundingBox();
    await page.mouse.move(rowEdge.x + 10, rowEdge.y + rowEdge.height / 2);
    await page.mouse.down();
    await page.mouse.move(rowEdge.x + 10, rowEdge.y + rowEdge.height / 2 + 20, { steps: 4 });
    await page.mouse.up();
    await page.waitForFunction(() => /^4[0-9]px$/.test(document.querySelectorAll('#spreadsheets .grid tbody tr')[1].style.height));
    await menu('spreadsheets', ['View', 'Freeze top row']);
    await page.waitForSelector(`${td('A1')}.frozen-row`);
    // Find and replace across the sheet.
    await menu('spreadsheets', ['Edit', 'Find and replace']);
    await page.fill('#spreadsheets .find-bar .find-input', 'pear');
    await page.keyboard.press('Enter');
    assert.equal(await page.textContent('#spreadsheets .namebox'), 'A3');
    await page.fill('#spreadsheets .find-bar .replace-input', 'Plum');
    await page.click('#spreadsheets .find-bar button:text-is("Replace all")');
    await settled('A3', 'Plum');
    await page.waitForSelector('#spreadsheets .find-status:text-is("Replaced in 1 cells")');
    await page.click('#spreadsheets .find-bar button[aria-label="Close"]');
    // Filter rows, then clear it.
    await page.click(td('A2'));
    await menu('spreadsheets', ['Data', 'Filter…']);
    await page.fill('.xls-dialog .xls-field:has-text("Data range") input', 'A1:B5');
    await page.selectOption('.xls-dialog select', 'A');
    await page.fill('.xls-dialog .xls-field:has-text("Contains") input', 'i');
    await page.click('.xls-dialog button[type="submit"]');
    await page.locator(td('A2')).waitFor({ state: 'hidden' });
    await page.locator(td('A3')).waitFor({ state: 'hidden' });
    await settled('A4', 'Fig');
    assert.match(await page.textContent('#spreadsheets .sheet-note'), /Filter: 2 rows hidden/);
    await menu('spreadsheets', ['Data', 'Clear filter']);
    await page.locator(td('A2')).waitFor({ state: 'visible' });
    // Conditional formatting: quantities above 25 get a red fill.
    await page.click(td('B2'));
    await page.click(td('B5'), { modifiers: ['Shift'] });
    await menu('spreadsheets', ['Format', 'Conditional formatting…']);
    await page.fill('.xls-dialog .xls-field:has-text("Value") input', '25');
    await page.click('.xls-dialog button[type="submit"]');
    await page.waitForFunction((sel) => getComputedStyle(document.querySelector(sel)).backgroundColor === 'rgb(244, 163, 173)', td('B4'));
    assert.notEqual(await style('B2', 'backgroundColor'), rgb('#f4a3ad'));
    // A column chart of the table; the inspector edits its title.
    await page.click(td('A1'));
    await page.click(td('B5'), { modifiers: ['Shift'] });
    await menu('spreadsheets', ['Insert', 'Chart', 'Column']);
    await page.waitForSelector('#spreadsheets .chart-frame svg');
    assert.equal(await page.locator('#spreadsheets .chart-frame .chart-bar').count(), 4);
    await page.click('#spreadsheets .chart-frame');
    await page.fill('#spreadsheets .xls-inspector input[aria-label="Title"]', 'Fruit');
    await page.keyboard.press('Enter');
    await page.waitForSelector('#spreadsheets .chart-frame .chart-title:text-is("Fruit")');
    // Sheets: add, rename in place; Undo and Redo both.
    await page.click('#spreadsheets .sheet-bar button[aria-label="New sheet"]');
    await page.waitForFunction(() => document.querySelectorAll('#spreadsheets .sheet-tab').length === 2);
    await page.dblclick('#spreadsheets .sheet-tab >> nth=1');
    await page.fill('#spreadsheets .sheet-tab-input', 'Data');
    await page.keyboard.press('Enter');
    await page.waitForSelector('#spreadsheets .sheet-tab:text-is("Data")');
    await page.keyboard.press('ControlOrMeta+z');
    await page.waitForSelector('#spreadsheets .sheet-tab:text-is("Sheet 2")');
    await page.keyboard.press('ControlOrMeta+z');
    await page.waitForFunction(() => document.querySelectorAll('#spreadsheets .sheet-tab').length === 1);
    await page.keyboard.press('ControlOrMeta+Shift+z');
    await page.keyboard.press('ControlOrMeta+Shift+z');
    await page.waitForSelector('#spreadsheets .sheet-tab:text-is("Data")');
    await page.click('#spreadsheets .sheet-tab >> nth=0');
    await settled('B6', '2.50E+01');
    await shoot(page, '24-spreadsheet-formatting');
    // Saved as XLSX and reopened: every change above survives.
    const saved = await downloadBytes(() => fileSave(page, 'spreadsheets'));
    assert.equal(saved.name, 'Untitled spreadsheet.xlsx');
    const reopened = async (name, rules = true, [average, date] = ['2.50E+01', '12/9/2025']) => {
      await opened('spreadsheets', name);
      await settled('B6', average);
      assert.deepEqual(await tabs(), ['Sheet1', 'Data']);
      assert.deepEqual(await Promise.all(['A3', 'B5', 'C2', 'D2'].map((r) => page.textContent(td(r)))), ['Plum', '40', '6.7', date]);
      assert.equal(await style('B1', 'color'), 'rgb(216, 30, 53)');
      assert.equal(await style('A1', 'backgroundColor'), 'rgb(250, 226, 154)');
      assert.equal(await style('B1', 'textAlign'), 'center');
      assert.match(await page.$eval(td('A1'), (n) => n.style.getPropertyValue('--edges')), /inset/);
      assert.equal(await page.$eval(td('A8'), (n) => n.colSpan), 2);
      assert.equal(await page.locator(`${td('A8')}.wrap`).count(), 1);
      assert.equal(await page.$eval('#spreadsheets .grid colgroup', (g) => g.children[2].style.width), '160px');
      assert.equal(await page.locator(`${td('A1')}.frozen-row`).count(), 1);
      if (rules) assert.equal(await style('B4', 'backgroundColor'), 'rgb(244, 163, 173)');
    };
    await open('spreadsheets', 'formatted.xlsx', saved.bytes);
    await reopened('formatted.xlsx');
    await page.waitForSelector('#spreadsheets .chart-frame .chart-title:text-is("Fruit")');
    assert.equal(await page.locator('#spreadsheets .chart-frame .chart-bar').count(), 4);
    // ODS cannot carry charts or conditional formats yet (the engine refuses rather than dropping them): converting
    // reports that; delete the chart and the rule, then convert.
    await saveAsFormat(page, 'spreadsheets', 'OpenDocument spreadsheet');
    await page.waitForSelector('#snackbar:has-text("not yet supported")');
    await page.click('#spreadsheets .chart-frame');
    await page.keyboard.press('Delete');
    await page.waitForFunction(() => !document.querySelector('#spreadsheets .chart-frame'));
    await page.click(td('B2'));
    await page.click(td('B5'), { modifiers: ['Shift'] });
    await menu('spreadsheets', ['Format', 'Clear conditional formatting']);
    await page.waitForFunction((sel) => getComputedStyle(document.querySelector(sel)).backgroundColor !== 'rgb(244, 163, 173)', td('B4'));
    // ODS number styles cover number, currency and percent patterns, not dates or scientific notation yet.
    for (const ref of ['B6', 'D2']) {
      await page.click(td(ref));
      await page.click('#spreadsheets .toolbar button[aria-label="Number formats"]');
      await page.click('.menu .menu-item:has(.menu-label:text-is("Automatic"))');
    }
    await settled('D2', '46000');
    const ods = await downloadAs('spreadsheets', 'OpenDocument spreadsheet');
    await open('spreadsheets', 'formatted.ods', ods.bytes);
    await reopened('formatted.ods', false, ['25', '46000']);
  });

  await step('Presentations: rendered slides (text, fonts, pixels), slide strip, notes, arrow keys, slide show; PPTX → ODP → reopened', async () => {
    await go('presentations');
    await open('presentations', 'sample.pptx');
    await opened('presentations', 'sample.pptx');
    const thumbs = page.locator('#presentations .thumb');
    const heading = (text) => slideHeading(page, text);
    assert.equal(await thumbs.count(), 2);
    await heading('Quarterly review');
    assert.equal(await page.inputValue('#presentations .notes-text'), 'Thank the team.');
    assert.equal(await page.getAttribute('#presentations .thumb >> nth=0', 'aria-selected'), 'true');
    await page.waitForSelector('#presentations .thumb >> nth=1 >> svg');
    const box = await page.locator('#presentations .slide-surface').boundingBox();
    assert.ok(Math.abs(box.width / box.height - 16 / 9) < 0.02, 'slides are 16:9');
    assert.ok(box.width > 800, `the slide fills the stage (${box.width})`);
    assert.ok(await page.locator('#presentations .slide-svg-host span[data-font]').count() > 0, 'text runs carry their font');
    const pixels = await slidePixels(page, '#presentations .slide-svg-host');
    assert.ok(pixels.dark > 0.001 && pixels.colors > 2, `the slide is drawn, not blank ${JSON.stringify(pixels)}`);
    await shoot(page, '08-presentation');
    await page.locator('#presentations .slide-stage').click({ position: { x: 5, y: 5 } });
    await page.keyboard.press('ArrowRight');
    await heading('Next steps');
    assert.equal(await page.getAttribute('#presentations .thumb >> nth=1', 'aria-selected'), 'true');
    assert.equal(await page.textContent('#presentations .slide-position'), 'Slide 2 of 2');
    await page.keyboard.press('ArrowLeft');
    await heading('Quarterly review');
    await page.keyboard.press('End');
    await heading('Next steps');
    await menu('presentations', ['Slide', 'First slide']);
    await heading('Quarterly review');
    await page.click('#presentations .toolbar button[aria-label="Next slide"]');
    await heading('Next steps');
    await menu('presentations', ['View', 'Speaker notes']);
    await page.waitForSelector('#presentations .slide-notes', { state: 'hidden' });
    await page.click('#presentations .toolbar button[aria-label="Speaker notes"]');
    await page.waitForSelector('#presentations .slide-notes');

    // Slide show from the first slide: keys move through the visible slides, presenter view shows the next one and notes.
    await menu('presentations', ['Slide', 'Play from the first slide']);
    const show = page.locator('.slideshow');
    await slideHeading(page, 'Quarterly review', '.slideshow .show-slide');
    await page.keyboard.press('ArrowRight');
    await slideHeading(page, 'Next steps', '.slideshow .show-slide');
    await page.keyboard.press('b');
    await show.locator('.show-blank.black').waitFor();
    await page.keyboard.press('Home');
    await slideHeading(page, 'Quarterly review', '.slideshow .show-slide');
    await page.keyboard.press('Escape');
    await show.waitFor({ state: 'detached' });
    await menu('presentations', ['Slide', 'Presenter view']);
    await show.locator('.show-next [role="heading"]').waitFor();
    assert.match(await show.locator('.show-notes').textContent(), /Thank the team\.|\S/);
    await page.keyboard.press('Escape');
    await show.waitFor({ state: 'detached' });

    const odp = await downloadAs('presentations', 'OpenDocument presentation');
    assert.equal(odp.name, 'sample.odp');
    assert.equal(odp.bytes.subarray(0, 2).toString(), 'PK');
    const pptx = await downloadAs('presentations', 'Microsoft PowerPoint');
    assert.equal(pptx.bytes.subarray(0, 2).toString(), 'PK');
    await open('presentations', 'sample.odp', odp.bytes);
    await opened('presentations', 'sample.odp');
    assert.equal(await thumbs.count(), 2);
    await heading('Quarterly review');
    await page.waitForFunction(() => document.querySelectorAll('#print-root .print-slide, #presentations .thumb svg').length >= 2);
    await page.evaluate(() => (window.print = () => (window.__printed = document.querySelectorAll('#print-root .print-slide svg').length)));
    await page.waitForTimeout(500);
    await menu('presentations', ['File', 'Print']);
    assert.equal(await page.evaluate(() => window.__printed), 2, 'every slide is printed');
    await page.evaluate(() => window.dispatchEvent(new Event('afterprint')));
  });

  await step('edit slides in place: text, formatting, objects, notes and slides as Undo steps; pictures survive; PDF; reopen the saved deck', async () => {
    await open('presentations', 'slide-picture.pptx');
    await opened('presentations', 'slide-picture.pptx');
    const stage = page.locator('#presentations .slide-svg-host');
    const picture = stage.locator('image').first();
    await page.waitForFunction(() => document.querySelector('#presentations .slide-svg-host image')?.getAttribute('href')?.startsWith('blob:'));
    const objects = () => stage.locator('g[data-object]').count();
    const before = await objects();
    const count = (n) => page.waitForFunction((n) => document.querySelectorAll('#presentations .slide-svg-host g[data-object]').length === n, n);
    const editor = page.locator('#presentations .slide-text-editor');
    const bold = () => page.evaluate(() => [...document.querySelectorAll('#presentations .slide-svg-host [role="heading"] span[data-font]')]
      .some((s) => /font-weight: (bold|700)/.test(s.getAttribute('style'))));

    // Insert › Text box opens the new box for typing; the slide's first text becomes its title.
    await menu('presentations', ['Insert', 'Text box']);
    await editor.waitFor();
    await page.keyboard.type('Снимок на слайде');
    await page.keyboard.press('Escape');
    await editor.waitFor({ state: 'detached' });
    await slideHeading(page, 'Снимок на слайде');
    await count(before + 1);

    // Bold through the Format menu on the selected box.
    const id = await stage.locator('g[data-object]:has([role="heading"])').getAttribute('data-object');
    await page.locator(`#presentations .kit-box[data-id="${id}"]`).click();
    await menu('presentations', ['Format', 'Bold']);
    await page.waitForFunction(() => [...document.querySelectorAll('#presentations .slide-svg-host [role="heading"] span[data-font]')]
      .some((s) => /font-weight: (bold|700)/.test(s.getAttribute('style'))));

    // Double-click opens a box again: replace its text in place.
    await page.locator(`#presentations .kit-box[data-id="${id}"]`).dblclick();
    await editor.waitFor();
    await page.keyboard.press('End');
    await page.keyboard.type('!');
    await page.keyboard.press('Escape');
    await slideHeading(page, 'Снимок на слайде!');
    assert.ok(await bold(), 'typing keeps the bold run');

    // A second box and the notes.
    await page.click('#presentations .toolbar button[aria-label="Text box"]');
    await editor.waitFor();
    await page.keyboard.type('Подпись');
    await page.keyboard.press('Escape');
    await stage.locator('span:text-is("Подпись")').waitFor();
    await page.fill('#presentations .notes-text', 'Проверка иллюстрации');
    await page.locator('#presentations .notes-text').blur();

    // Every request is an Undo step: notes, text, insert, typing, bold, text, insert. Redo brings them all back.
    const undo = () => menu('presentations', ['Edit', 'Undo']);
    const redo = () => menu('presentations', ['Edit', 'Redo']);
    await undo();
    await page.waitForFunction(() => document.querySelector('#presentations .notes-text').value !== 'Проверка иллюстрации');
    await undo();
    await undo();
    await count(before + 1);
    await undo();
    await slideHeading(page, 'Снимок на слайде');
    await undo();
    await page.waitForFunction(() => !document.querySelector('#presentations .slide-svg-host [role="heading"] span[style*="font-weight: 700"], #presentations .slide-svg-host [role="heading"] span[style*="font-weight: bold"]'));
    await undo();
    await undo();
    await count(before);
    for (let i = 0; i < 7; i++) await redo();
    await page.waitForFunction(() => document.querySelector('#presentations .notes-text').value === 'Проверка иллюстрации');
    await slideHeading(page, 'Снимок на слайде!');
    assert.ok(await bold(), 'Redo restores the bold run');
    await stage.locator('span:text-is("Подпись")').waitFor();
    assert.match(await picture.getAttribute('href'), /^blob:/);
    await shoot(page, 'presentation-picture');

    // A new slide with a layout, typed into its title prompt.
    const slides = await page.locator('#presentations .thumb').count();
    await menu('presentations', ['Slide', 'New slide', 'Title and content']);
    await page.waitForFunction((n) => document.querySelectorAll('#presentations .thumb').length === n + 1, slides);
    await page.waitForSelector('#presentations .slide-svg-host .slide-prompt');
    const prompt = await stage.locator('g[data-object]:has(.slide-prompt)').first().getAttribute('data-object');
    await page.locator(`#presentations .kit-box[data-id="${prompt}"]`).dblclick();
    await editor.waitFor();
    await page.keyboard.type('Последний слайд');
    await page.keyboard.press('Escape');
    await slideHeading(page, 'Последний слайд');

    // PDF: laid out by the engine (a copy; the deck stays open): one page per slide, the edited slide's text selectable.
    const pdf = await downloadAs('presentations', 'PDF');
    assert.equal(pdf.name, `${await page.inputValue('#presentations .file-name')}.pdf`);
    assert.equal(pdf.bytes.subarray(0, 5).toString(), '%PDF-');
    const pdfPages = await pdfText(pdf.bytes);
    assert.equal(pdfPages.length, slides + 1);
    assert.ok(pdfPages.some((p) => p.replace(/\s/g, '').includes('Последнийслайд')), pdfPages.join(' | '));
    assert.ok(pdfPages.some((p) => p.replace(/\s/g, '').includes('Снимокнаслайде!')), pdfPages.join(' | '));
    assert.ok(await page.locator('#presentations .thumb').count() === slides + 1, 'the deck stays open');

    const pptx = await downloadAs('presentations', 'Microsoft PowerPoint');
    await open('presentations', 'edited-artwork.pptx', pptx.bytes);
    await opened('presentations', 'edited-artwork.pptx');
    assert.equal(await page.locator('#presentations .thumb').count(), slides + 1);
    await slideHeading(page, 'Снимок на слайде!');
    await stage.locator('span:text-is("Подпись")').waitFor();
    assert.equal(await page.inputValue('#presentations .notes-text'), 'Проверка иллюстрации');
    await page.waitForFunction(() => document.querySelector('#presentations .slide-svg-host image')?.getAttribute('href')?.startsWith('blob:'));
    const shown = await slidePixels(page, '#presentations .slide-svg-host');
    assert.ok(shown.colors > 8, `the picture is drawn ${JSON.stringify(shown)}`);
    await page.locator('#presentations .thumb').last().click();
    await slideHeading(page, 'Последний слайд');
  });

  // PDF: every page in one scrolling column, edited through the shared pdf42 core (one Undo step per command) and
  // drawn from the engine's current snapshot, so what is shown is what downloads.
  const pdfPages = (n) => page.waitForFunction((n) => document.querySelectorAll('#pdf .pdf-page').length === n
    && document.querySelector('#pdf .pdf-page.ready'), n);
  const pdfBoxes = (i) => page.locator('#pdf .pdf-page').nth(i).locator('.kit-box').count();
  const waitBoxes = (i, n) => page.waitForFunction(([i, n]) => document.querySelectorAll('#pdf .pdf-page')[i]
    ?.querySelectorAll('.kit-box').length === n, [i, n]);
  const pdfTool = (id) => page.click(`#pdf .toolbar button[data-tool="${id}"]`);
  /** Drags across page `i` between two points given as fractions of the page. */
  const pdfDrag = async (i, [x0, y0], [x1, y1]) => {
    const target = page.locator('#pdf .pdf-page').nth(i);
    await target.scrollIntoViewIfNeeded();
    const b = await target.boundingBox();
    await page.mouse.move(b.x + x0 * b.width, b.y + y0 * b.height);
    await page.mouse.down();
    await page.mouse.move(b.x + x1 * b.width, b.y + y1 * b.height, { steps: 8 });
    await page.mouse.up();
  };
  const pageShapes = () => page.locator('#pdf .pdf-page').evaluateAll(ps => ps.map(p => p.offsetWidth > p.offsetHeight ? 'wide' : 'tall'));
  const latin = (bytes) => bytes.toString('latin1');
  /** A two-page PDF whose pages draw one shared content stream (built here, so its offsets are exact). */
  const twoPagesOneContent = () => {
    const stream = 'BT /F1 18 Tf 20 100 Td (DRAWN-TWICE) Tj ET';
    const objects = ['<< /Type /Catalog /Pages 2 0 R >>', '<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>',
      '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 6 0 R >> >> /Contents 5 0 R >>',
      '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 6 0 R >> >> /Contents 5 0 R >>',
      `<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`, '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>'];
    let out = '%PDF-1.4\n';
    const offsets = objects.map((body, i) => { const at = out.length; out += `${i + 1} 0 obj\n${body}\nendobj\n`; return at; });
    const xref = out.length;
    out += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((o) => `${String(o).padStart(10, '0')} 00000 n \n`).join('')}`;
    out += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
    return Buffer.from(out, 'latin1');
  };
  const subtypes = (bytes, name) => (latin(bytes).match(new RegExp(`/Subtype\\s*/${name}\\b`, 'g')) ?? []).length;

  await step('PDF: all pages in a column with thumbnails, go to page, zoom, search highlights and the document inspector', async () => {
    await go('pdf');
    await open('pdf', 'sample.pdf');
    await opened('pdf', 'sample.pdf');
    await pdfPages(2);
    // Both fixture pages carry the same heading; page 1 also has the "Approved by" field, which the editor shows as an
    // input over the page instead of in the canvas pixels.
    const ink = (i) => page.locator('#pdf .pdf-page canvas.pdf-paper').nth(i).evaluate(c => {
      const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
      let dark = 0;
      for (let k = 0; k < d.length; k += 4) if (d[k] < 128 && d[k + 3] > 0) dark++;
      return dark;
    });
    await page.waitForFunction(() => document.querySelectorAll('#pdf .pdf-page.ready').length === 2);
    assert.ok(await ink(0) > 500 && await ink(1) > 500, 'both pages render their text');
    assert.equal(await page.inputValue('#pdf .pdf-page >> nth=0 >> .pdf-field'), 'Anna Smith');
    assert.equal(await page.locator('#pdf .kit-rail .kit-thumb').count(), 2);
    await page.fill('#pdf .pdf-goto', '2');
    await page.press('#pdf .pdf-goto', 'Enter');
    await page.waitForFunction(() => document.querySelector('#pdf .kit-thumb[aria-selected="true"] .kit-thumb-number')?.textContent === '2');
    const width = await page.locator('#pdf .pdf-page').first().evaluate(p => p.offsetWidth);
    await menu('pdf', ['View', 'Zoom in']);
    await page.waitForFunction((w) => document.querySelector('#pdf .pdf-page').offsetWidth > w, width);
    await menu('pdf', ['View', 'Fit width']);
    await page.waitForFunction((w) => Math.abs(document.querySelector('#pdf .pdf-page').offsetWidth - w) < 2, width);
    await page.fill('#pdf .pdf-search', 'quarterly');
    await page.press('#pdf .pdf-search', 'Enter');
    await page.waitForSelector('#pdf .pdf-hit.current');
    await page.waitForFunction(() => document.querySelector('#pdf .pdf-search-count')?.textContent === '1 / 2');
    await page.press('#pdf .pdf-search', 'Escape');
    await page.waitForFunction(() => [...document.querySelectorAll('#pdf .pdf-inspector input')].some(i => i.value === 'OFF42 test'));
    // The inspector's sections are tabs (Document, Bookmarks, Attachments, …); each shows its own content.
    const inspectorTab = (name) => page.click(`#pdf .inspector-tabs [role="tab"]:text-is("${name}")`);
    await inspectorTab('Bookmarks');
    await page.waitForSelector('#pdf .pdf-bookmarks .link-button:text-is("Revenue")');
    await inspectorTab('Attachments');
    await page.waitForSelector('#pdf .pdf-attachments .link-button:text-is("notes.txt")');
    await inspectorTab('Document');
    await page.waitForSelector('#pdf .pdf-field[aria-label="Approved by"]');
    await shoot(page, '09-pdf');
    await page.click('#pdf .menubar-item:text-is("File")');
    assert.equal(await page.locator('.menu [data-action="save_as"]').isEnabled(), true);
    assert.equal(await page.locator('.menu .menu-item:has-text("Print")').count(), 0, 'native PDF printing is separate from canvas preview');
    await page.keyboard.press('Escape');
    const pdf = await downloadBytes(() => fileSave(page, 'pdf'));
    assert.equal(pdf.name, 'sample.pdf');
    assert.equal(pdf.bytes.subarray(0, 4).toString(), '%PDF');
  });

  await step('PDF: markup, a form value and PDF ▸ Sign as Undo steps; the signature moves; download and reopen keep all of it', async () => {
    await open('pdf', 'multi-page.pdf');
    await opened('pdf', 'multi-page.pdf');
    await pdfPages(5);
    await pdfTool('highlight');
    await pdfDrag(0, [0.115, 0.132], [0.62, 0.134]);
    await waitBoxes(0, 1);
    await pdfTool('rectangle');
    await pdfDrag(0, [0.7, 0.3], [0.9, 0.4]);
    await waitBoxes(0, 2);
    await pdfTool('pen');
    await pdfDrag(0, [0.2, 0.45], [0.5, 0.5]);
    await waitBoxes(0, 3);
    // Undo pressed while nothing is pending, and again right after a new stroke: both are applied in order.
    await menu('pdf', ['Edit', 'Undo']);
    await waitBoxes(0, 2);
    await menu('pdf', ['Edit', 'Redo']);
    await waitBoxes(0, 3);
    // Sign from the PDF editor: a generated handwritten signature placed on the page and selected.
    await menu('pdf', ['Insert', 'Sign…']);
    const marks = page.locator('.marks-dialog');
    await marks.locator('input[autocomplete="name"]').fill('Demo Writer');
    await marks.locator('.marks-grid .marks-tile').first().waitFor();
    await marks.locator('.marks-grid .marks-tile').first().click();
    await marks.locator('.pill-button:has-text("Insert")').click();
    await waitBoxes(0, 4);
    const signature = page.locator('#pdf .pdf-page').first().locator('.kit-box.selected, .kit-box[aria-selected="true"]').first();
    await signature.waitFor();
    const before = await signature.boundingBox();
    await page.mouse.move(before.x + before.width / 2, before.y + before.height / 2);
    await page.mouse.down();
    await page.mouse.move(before.x + before.width / 2, before.y + before.height / 2 + 120, { steps: 8 });
    await page.mouse.up();
    await page.waitForFunction((y) => {
      const box = document.querySelector('#pdf .pdf-page .kit-box.selected, #pdf .pdf-page .kit-box[aria-selected="true"]');
      return box && box.getBoundingClientRect().y > y + 80;
    }, before.y);
    // A stamp from the same dialog, placed on the current page.
    await page.fill('#pdf .pdf-goto', '1');
    await page.press('#pdf .pdf-goto', 'Enter');
    await menu('pdf', ['Insert', 'Stamp…']);
    await marks.locator('.pill-button:has-text("Insert")').waitFor();
    await page.waitForFunction(() => !document.querySelector('.marks-dialog .pill-button')?.disabled);
    await marks.locator('.pill-button:has-text("Insert")').click();
    await waitBoxes(0, 5);
    // A form field filled on the page.
    await page.locator('#pdf .pdf-field[aria-label="Reviewer"]').scrollIntoViewIfNeeded();
    await page.fill('#pdf .pdf-field[aria-label="Reviewer"]', 'Jane Roe');
    await page.press('#pdf .pdf-field[aria-label="Reviewer"]', 'Tab');
    await shoot(page, '13-pdf-sign');
    const saved = await downloadBytes(() => fileSave(page, 'pdf'));
    assert.equal(saved.name, 'multi-page.pdf');
    assert.equal(subtypes(saved.bytes, 'Stamp'), 2, 'signature and stamp are image stamps');
    assert.equal(subtypes(saved.bytes, 'Highlight'), 1);
    assert.equal(subtypes(saved.bytes, 'Square'), 1);
    assert.equal(subtypes(saved.bytes, 'Ink'), 1);
    assert.match(latin(saved.bytes), /\/V\s*\(Jane Roe\)/);
    await open('pdf', 'reopened.pdf', saved.bytes);
    await opened('pdf', 'reopened.pdf');
    await pdfPages(5);
    await waitBoxes(0, 5);
    assert.equal(await page.inputValue('#pdf .pdf-field[aria-label="Reviewer"]'), 'Jane Roe');
  });

  await step('PDF: page commands (thumbnail menu, drag reorder, insert pages from a PDF), watermark and page numbers with Undo', async () => {
    await open('pdf', 'multi-page.pdf');
    await opened('pdf', 'multi-page.pdf');
    await pdfPages(5);
    await page.locator('#pdf .kit-thumb').nth(1).click({ button: 'right' });
    await page.locator('.menu .menu-item:has(.menu-label:text-is("Rotate right"))').click();
    await page.waitForFunction(() => document.querySelectorAll('#pdf .pdf-page')[1]?.offsetWidth > document.querySelectorAll('#pdf .pdf-page')[1]?.offsetHeight);
    assert.deepEqual(await pageShapes(), ['tall', 'wide', 'tall', 'tall', 'tall']);
    await menu('pdf', ['Edit', 'Undo']);
    await page.waitForFunction(() => document.querySelectorAll('#pdf .pdf-page')[1]?.offsetWidth < document.querySelectorAll('#pdf .pdf-page')[1]?.offsetHeight);
    await menu('pdf', ['Edit', 'Redo']);
    await page.waitForFunction(() => document.querySelectorAll('#pdf .pdf-page')[1]?.offsetWidth > document.querySelectorAll('#pdf .pdf-page')[1]?.offsetHeight);
    // Drag the rotated page to the end.
    await page.evaluate(() => {
      // HTML5 drag and drop between thumbnails (Playwright's mouse drag does not start one in this rail).
      const thumbs = [...document.querySelectorAll('#pdf .kit-thumb')];
      const data = new DataTransfer(), target = thumbs[4], y = target.getBoundingClientRect().bottom - 4;
      thumbs[1].dispatchEvent(new DragEvent('dragstart', { bubbles: true, dataTransfer: data }));
      target.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: data, clientY: y }));
      target.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: data, clientY: y }));
      thumbs[1].dispatchEvent(new DragEvent('dragend', { bubbles: true, dataTransfer: data }));
    });
    await page.waitForFunction(() => document.querySelectorAll('#pdf .pdf-page')[1]?.offsetWidth < document.querySelectorAll('#pdf .pdf-page')[1]?.offsetHeight);
    const shapes = await pageShapes();
    assert.equal(shapes.indexOf('wide') >= 3, true, `the rotated page moved down: ${shapes}`);
    // Insert ▸ Insert pages from PDF: the three pages of the export fixture after the current page. (A PDF with its
    // own bookmarks or attachments is refused by the core with a message, as on the desktop.)
    const [chooser] = await Promise.all([page.waitForEvent('filechooser'), menu('pdf', ['Insert', 'Insert pages from PDF…'])]);
    await chooser.setFiles(join(root, '../rust/apps/pdf42/fixtures/page-export.pdf'));
    await pdfPages(8);
    await menu('pdf', ['Tools', 'Watermark…']);
    await page.locator('.pdf-dialog input').first().fill('DRAFT QA');
    await page.locator('.pdf-dialog .pill-button').click();
    await page.waitForFunction(() => !document.querySelector('.pdf-dialog[open]'));
    await menu('pdf', ['Tools', 'Page numbers…']);
    await page.locator('.pdf-dialog .pill-button').click();
    await page.waitForFunction(() => !document.querySelector('.pdf-dialog[open]'));
    const decorated = await downloadBytes(() => fileSave(page, 'pdf'));
    assert.match(latin(decorated.bytes), /\/Count 8\b/);
    assert.match(latin(decorated.bytes), /\/Rotate 90\b/);
    await menu('pdf', ['Edit', 'Undo']);
    await menu('pdf', ['Edit', 'Undo']);
    await menu('pdf', ['Edit', 'Undo']);
    await pdfPages(5);
    // Undo moved away from the downloaded state, so opening another file asks first.
    await open('pdf', 'decorated.pdf', decorated.bytes);
    await page.waitForSelector('#confirm[open]');
    await page.click('#confirm-ok');
    await opened('pdf', 'decorated.pdf');
    await pdfPages(8);
    // Watermark and page numbers are baked into the saved pages as outlines in form XObjects (not searchable text):
    // the reopened first page shows the red watermark.
    assert.match(latin(decorated.bytes), /Off42Decoration/);
    await page.waitForFunction(() => {
      const c = document.querySelector('#pdf .pdf-page.ready canvas.pdf-paper');
      if (!c) return false;
      const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
      let red = 0;
      for (let k = 0; k < d.length; k += 4) if (d[k] - d[k + 1] > 40 && d[k] - d[k + 2] > 40) red++;
      return red > 2000;
    });
  });

  await step('PDF: redaction works on ordinary multi-page files (bookmarks, forms, shared fonts), is refused where the page content is drawn twice, asks first, and removes the text; Protect with password reopens only with the password', async () => {
    const search = async (text, found) => {
      await page.fill('#pdf .pdf-search', text);
      await page.press('#pdf .pdf-search', 'Enter');
      if (found) await page.waitForSelector('#pdf .pdf-hit.current');
      else await page.waitForFunction(() => document.querySelector('#pdf .pdf-search-count')?.textContent === 'No matches');
      await page.press('#pdf .pdf-search', 'Escape');
    };
    // Bookmarks and form fields (regression: the tool used to refuse such files): page 1 is redacted, the other pages,
    // their text, the form and the bookmarks stay.
    await open('pdf', 'multi-page.pdf');
    await opened('pdf', 'multi-page.pdf');
    await pdfPages(5);
    await menu('pdf', ['Tools', 'Redact area']);
    await pdfDrag(0, [0.05, 0.02], [0.95, 0.3]);
    await page.waitForSelector('#confirm[open]');
    await page.click('#confirm-ok');
    await page.waitForSelector('#snackbar:has-text("Area redacted")');
    const multi = await downloadBytes(() => fileSave(page, 'pdf'));
    await open('pdf', 'multi-redacted.pdf', multi.bytes);
    await opened('pdf', 'multi-redacted.pdf');
    await pdfPages(5);
    await search('of page 1.', false);
    await search('of page 3.', true);
    await page.waitForFunction(() => document.querySelectorAll('#pdf .pdf-bookmarks li').length === 5);
    assert.match(latin(multi.bytes), /\/AcroForm\b/);
    // A page whose font is shared with the other pages (regression: refused before): its text goes, the others stay.
    await open('pdf', 'page-export.pdf', readFileSync(join(root, '../rust/apps/pdf42/fixtures/page-export.pdf')));
    await opened('pdf', 'page-export.pdf');
    await pdfPages(3);
    await menu('pdf', ['Tools', 'Redact area']);
    await pdfDrag(0, [0.05, 0.02], [0.95, 0.3]);
    await page.waitForSelector('#confirm[open]');
    await page.click('#confirm-ok');
    await page.waitForSelector('#snackbar:has-text("Area redacted")');
    const shared = await downloadBytes(() => fileSave(page, 'pdf'));
    await open('pdf', 'shared-redacted.pdf', shared.bytes);
    await opened('pdf', 'shared-redacted.pdf');
    await pdfPages(3);
    await search('PAGE-ONE', false);
    await search('PAGE-TWO', true);
    // Two pages drawing the same content stream: redacting one would leave the words in the file, so the core refuses
    // and nothing changes.
    await open('pdf', 'drawn-twice.pdf', twoPagesOneContent());
    await opened('pdf', 'drawn-twice.pdf');
    await pdfPages(2);
    await menu('pdf', ['Tools', 'Redact area']);
    await pdfDrag(0, [0.05, 0.02], [0.95, 0.3]);
    await page.waitForSelector('#confirm[open]');
    await page.click('#confirm-ok');
    await page.waitForSelector('#snackbar:has-text("also drawn on another page")');
    assert.equal(await page.getAttribute('#pdf .bar-tools button[aria-label^="Undo"]', 'disabled'), '', 'nothing changed');
    // A self-contained page: cancel first (the text stays searchable), then confirm.
    await open('pdf', 'redact-one-page.pdf');
    await opened('pdf', 'redact-one-page.pdf');
    await pdfPages(1);
    await menu('pdf', ['Tools', 'Redact area']);
    await pdfDrag(0, [0.05, 0.02], [0.95, 0.15]);
    await page.waitForSelector('#confirm[open]');
    assert.match(await page.textContent('#confirm-text'), /removed for good/);
    await page.click('#confirm-cancel');
    await page.fill('#pdf .pdf-search', '4242-SECRET');
    await page.press('#pdf .pdf-search', 'Enter');
    await page.waitForSelector('#pdf .pdf-hit.current');
    await page.press('#pdf .pdf-search', 'Escape');
    await menu('pdf', ['Tools', 'Redact area']);
    await pdfDrag(0, [0.05, 0.02], [0.95, 0.15]);
    await page.waitForSelector('#confirm[open]');
    await page.click('#confirm-ok');
    await page.waitForSelector('#snackbar:has-text("Area redacted")');
    const redacted = await downloadBytes(() => fileSave(page, 'pdf'));
    assert.ok(!latin(redacted.bytes).includes('SECRET'), 'the hidden text is not in the file');
    await open('pdf', 'redacted.pdf', redacted.bytes);
    await opened('pdf', 'redacted.pdf');
    await pdfPages(1);
    await page.fill('#pdf .pdf-search', '4242-SECRET');
    await page.press('#pdf .pdf-search', 'Enter');
    await page.waitForFunction(() => document.querySelector('#pdf .pdf-search-count')?.textContent === 'No matches');
    await page.press('#pdf .pdf-search', 'Escape');
    // Protect with password downloads an encrypted copy; opening it asks for the password.
    const protectedFile = await downloadBytes(async () => {
      await saveAsFormat(page, 'pdf', 'Protect with password…');
      const fields = page.locator('.pdf-dialog input[type="password"]');
      await fields.nth(0).fill('s3cret-42');
      await fields.nth(1).fill('s3cret-42');
      await page.locator('.pdf-dialog .pill-button').click();
    });
    assert.match(latin(protectedFile.bytes), /\/Encrypt\b/);
    await open('pdf', 'locked.pdf', protectedFile.bytes);
    await page.waitForSelector('.pdf-dialog input[type="password"]');
    await page.fill('.pdf-dialog input[type="password"]', 'wrong');
    await page.locator('.pdf-dialog .pill-button').click();
    await page.waitForSelector('.pdf-dialog[open] p:text-is("That password is not correct. Try again.")');
    await page.fill('.pdf-dialog input[type="password"]', 's3cret-42');
    await page.locator('.pdf-dialog .pill-button').click();
    await opened('pdf', 'locked.pdf');
    await pdfPages(1);
    await menu('pdf', ['File', 'Close']);
    await page.waitForSelector('#pdf .recent-row:has-text("multi-page.pdf")');
  });

  await step('LBL42: template chooser for A4 sheets and label printers, a template in the editor frame (label, data table, sheet), '
    + 'skipped stickers, text/fill/outline/shape editing, move and resize on the canvas with Undo/Redo, column marks on the label, '
    + 'palette and layouts, list import keeping 000742, problems in place, test sheet, calibration, PDF, another sheet, printer file, '
    + '.lbl42 round trip', async () => {
    await go('lbl42');
    await page.waitForSelector('#lbl42 .home-side .app-title h1:text-is("Labels")');
    await page.evaluate(() => localStorage.removeItem('off42.lbl42.home'));
    const summary = (pattern) => page.waitForFunction((source) => new RegExp(source).test(document.querySelector('#lbl42 .lbl-summary')?.textContent ?? ''),
      pattern.source);
    const view = (n) => page.click(`#lbl42 .lbl-view [role="radio"]:nth-child(${n})`);
    // The shared start window: New label, From Template… and Open File… on the left; From Template… opens one chooser
    // (the templates window): every template drawn by the core on its whole A4 sheet, the blank label first.
    assert.deepEqual(await page.locator('#lbl42 .home-actions button > span').allTextContents(), ['New label', 'From Template…', 'Open File…']);
    await page.click('#lbl42 .home-template');
    await page.waitForSelector('#lbl42 dialog.templates-window[open]');
    assert.equal(await page.textContent('#lbl42 .new-pane .lbl-choose h2'), 'Choose a label template');
    assert.equal(await page.getAttribute('#lbl42 .lbl-home-target [role="radio"]:nth-child(1)', 'aria-checked'), 'true');
    await page.waitForFunction(() => document.querySelectorAll('#lbl42 .lbl-choose .lbl-card :is(.lbl-thumb, .lbl-sample) img').length === 15, null, { timeout: 30_000 });
    const shelf = async (name) => {
      await page.click(`#lbl42 .lbl-cat[data-shelf="${name}"]`);
      return page.locator('#lbl42 .lbl-choose .lbl-card').evaluateAll((cards) => cards.map((c) => c.dataset.template));
    };
    assert.deepEqual(await shelf('home'), ['blank', 'jars', 'moving', 'addresses', 'names', 'wifi', 'prices']);
    assert.deepEqual(await shelf('pro'), ['stock-items', 'location', 'component', 'reel', 'asset', 'cable-flag', 'serials', 'gs1']);
    assert.equal(await page.textContent('#lbl42 .lbl-cat[data-shelf="pro"]'), 'Warehouse and production');
    await shelf('all');
    // Labels per sheet and size; roll templates name the printer roll.
    const stockCard = '#lbl42 .lbl-card[data-template="stock-items"]';
    assert.equal(await page.textContent(`${stockCard} .lbl-buy`), '24 per sheet · 70 × 37.03 mm');
    assert.equal(await page.textContent('#lbl42 .lbl-card[data-template="location"] .lbl-buy'), 'Label printer · 100 × 50 mm roll');
    // A label printer: printer and label size, then every template laid out for that label; the ones that do not fit are named.
    await page.click('#lbl42 .lbl-home-target [role="radio"]:nth-child(2)');
    await page.selectOption('#lbl42 .lbl-home-printer', 'zebra-zd421-203');
    await page.selectOption('#lbl42 .lbl-home-size', '100x50');
    await page.waitForFunction(() => document.querySelectorAll('#lbl42 .lbl-cards.rolls .lbl-card .lbl-sample img').length >= 6, null, { timeout: 60_000 });
    assert.equal(await page.locator('#lbl42 .lbl-cards.rolls .lbl-card[data-template="location"]').count(), 1);
    await page.selectOption('#lbl42 .lbl-home-printer', 'brother-ql800-300');
    assert.deepEqual(await page.locator('#lbl42 .lbl-home-size option').evaluateAll((o) => o.map((x) => x.value)), ['62x29', '62x100']);
    await shoot(page, '10-lbl42-gallery');
    await page.click('#lbl42 .lbl-home-target [role="radio"]:nth-child(1)');
    await page.waitForSelector(`${stockCard} .lbl-thumb img`);

    // A template opens in the editor frame with the label itself on the canvas and its data table under it.
    await page.click(stockCard);
    await opened('lbl42', 'Stock items with Data Matrix.lbl42');
    await page.waitForSelector('#lbl42 .lbl-canvas.big .lbl-art-image');
    await summary(/^Labels: 6 · sheets: 1 · free left: 18$/);
    assert.equal(await page.getAttribute('#lbl42 .lbl-view [role="radio"]:nth-child(1)', 'aria-checked'), 'true');
    assert.ok(await page.isVisible('#lbl42 .lbl-data-panel .lbl-table'), 'the data table is under the canvas');
    await page.click('#lbl42 .lbl-data-toggle');
    assert.ok(await page.isHidden('#lbl42 .lbl-data-panel'));
    await page.click('#lbl42 .lbl-data-toggle');
    assert.ok(await page.isVisible('#lbl42 .lbl-data-panel'));
    // The sheet view: the real A4 sheet, and the sheet itself in the inspector.
    await view(2);
    await page.waitForSelector('#lbl42 .lbl-sheet img');
    assert.equal(await page.locator('#lbl42 .lbl-place').count(), 24);
    assert.equal(await page.locator('#lbl42 .lbl-place.filled').count(), 6);
    const sheet = await page.locator('#lbl42 .lbl-sheet').boundingBox();
    assert.ok(Math.abs(sheet.width / sheet.height - 210 / 297) < 0.005, 'A4 proportions');
    await page.waitForFunction(() => /APLI 01212.*24 per sheet.*also fits: APLI 01273/.test(document.querySelector('#lbl42 .lbl-stock-info')?.textContent ?? ''));
    assert.match(await page.textContent('#lbl42 .lbl-check-box'), /no problems/);
    // Each different: clicking a label selects its row.
    await page.click('#lbl42 .lbl-place[data-slot="3"]');
    await page.waitForSelector('#lbl42 .lbl-table tr.current[data-row="1"]');
    assert.equal(await page.textContent('#lbl42 .lbl-caption'), 'Label 4 of 6 · row 3 · 70 × 37.03 mm');
    // Stickers already peeled off the first sheet are skipped (data strip) and shown hatched on the sheet.
    const skip = async (n) => { await page.fill('#lbl42 .lbl-skip', String(n)); await page.press('#lbl42 .lbl-skip', 'Enter'); };
    await skip(1);
    await summary(/skipped: 1 · free left: 17$/);
    await skip(2);
    await summary(/skipped: 2 · free left: 16$/);
    await page.waitForFunction(() => document.querySelectorAll('#lbl42 .lbl-place.used').length === 2);
    await skip(1);
    await summary(/skipped: 1 · free left: 17$/);

    // Elements: back to the label, select in the layer list, edit with a column chip; the column is marked on the label.
    await view(1);
    const canvasImage = () => page.getAttribute('#lbl42 .lbl-canvas.big .lbl-art-image', 'src');
    await page.click('#lbl42 .lbl-layer[data-element="e3"]');
    // Double-clicking the text on the canvas opens it for typing. The press captures the pointer, so the dblclick lands
    // on the layer rather than the box (regression for the shared ObjectLayer).
    const textBox = await page.locator('#lbl42 .lbl-canvas.big .kit-box.selected').boundingBox();
    await page.evaluate(() => document.activeElement?.blur());
    await page.mouse.dblclick(textBox.x + textBox.width / 2, textBox.y + textBox.height / 2);
    await page.waitForFunction(() => document.activeElement?.classList.contains('lbl-content'), null, { timeout: 5000 });
    const before = await canvasImage();
    await page.fill('#lbl42 .lbl-content', 'Item ');
    await page.click('#lbl42 .lbl-columns .lbl-chip[data-column="Description"]');
    assert.equal(await page.inputValue('#lbl42 .lbl-content'), 'Item {Description}');
    await page.waitForFunction((src) => document.querySelector('#lbl42 .lbl-canvas.big .lbl-art-image')?.getAttribute('src') !== src, before);
    assert.equal(await page.getAttribute('#lbl42 .bar-tools button[aria-label^="Undo"]', 'disabled'), null, 'typing is an Undo step');
    await page.waitForFunction(() => [...document.querySelectorAll('#lbl42 .lbl-bind-chip')].some((c) => c.textContent === 'Description'));

    // Graphics: a star with a gradient fill and a dotted outline, then moved and resized on the label canvas.
    const layers = () => page.locator('#lbl42 .lbl-layer').count();
    const count0 = await layers();
    await menu('lbl42', ['Insert', 'Shape', 'Star']);
    await page.waitForFunction((n) => document.querySelectorAll('#lbl42 .lbl-layer').length === n + 1, count0);
    assert.equal(await page.textContent('#lbl42 .lbl-layer[aria-selected="true"] .lbl-layer-name'), 'Star');
    assert.equal(await page.inputValue('#lbl42 .lbl-fill-kind'), 'solid');
    await page.selectOption('#lbl42 .lbl-fill-kind', 'linear');
    await page.waitForSelector('#lbl42 .lbl-wells .kit-well');
    await page.click('#lbl42 .workspace-inspector [role="radio"][aria-label="Dots"]');
    const xField = '#lbl42 .workspace-inspector .kit-number-field:has(.kit-number-label:text-is("X")) input';
    const wField = '#lbl42 .workspace-inspector .kit-number-field:has(.kit-number-label:text-is("W")) input';
    const until = async (test) => {
      for (let i = 0; i < 100; i++) { if (await test()) return; await page.waitForTimeout(100); }
      throw new Error('timed out waiting for the inspector field');
    };
    const x0 = Number(await page.inputValue(xField));
    const w0 = Number(await page.inputValue(wField));
    const box = await page.locator('#lbl42 .lbl-canvas.big .kit-box.selected').boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2 + 15, box.y + box.height / 2 + 4, { steps: 6 });
    await page.mouse.up();
    await until(async () => Number(await page.inputValue(xField)) > x0);
    const x1 = Number(await page.inputValue(xField));
    const handle = await page.locator('#lbl42 .lbl-canvas.big .kit-box.selected .kit-handle.e').boundingBox();
    await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
    await page.mouse.down();
    await page.mouse.move(handle.x + 20, handle.y + handle.height / 2, { steps: 6 });
    await page.mouse.up();
    await until(async () => Number(await page.inputValue(wField)) > w0);
    const w1 = Number(await page.inputValue(wField));
    // Undo: the resize, then the move, one gesture each; Redo brings both back.
    const undo = () => page.click('#lbl42 .bar-tools button[aria-label^="Undo"]');
    const redo = () => page.click('#lbl42 .bar-tools button[aria-label^="Redo"]');
    await undo();
    await until(async () => Number(await page.inputValue(wField)) === w0);
    assert.equal(Number(await page.inputValue(xField)), x1);
    await undo();
    await until(async () => Number(await page.inputValue(xField)) === x0);
    await redo();
    await redo();
    await until(async () => Number(await page.inputValue(wField)) === w1);
    assert.equal(Number(await page.inputValue(xField)), x1);
    await shoot(page, '11-lbl42-editor');
    await page.click('#lbl42 .lbl-delete');
    await page.waitForFunction((n) => document.querySelectorAll('#lbl42 .lbl-layer').length === n, count0);

    // Nothing selected: the template's layouts for this sticker and the palettes.
    await page.click('#lbl42 .lbl-layer[data-element="e3"]');
    await page.locator('#lbl42 .lbl-canvas.big .kit-layer').press('Escape');
    await page.waitForSelector('#lbl42 .lbl-variant img');
    await page.click('#lbl42 .kit-section-header:has-text("Palettes")');
    const labelBefore = await canvasImage();
    await page.click('#lbl42 .lbl-palette[data-palette="sea"]');
    await page.waitForFunction((src) => document.querySelector('#lbl42 .lbl-canvas.big .lbl-art-image')?.getAttribute('src') !== src, labelBefore);
    await undo();

    // A CSV list keeps cells as written: 000742 stays 000742; several rows make a list (copies per row, not numbering).
    await page.setInputFiles('#lbl42 input[type="file"][accept*=".csv"]', { name: 'parts.csv', mimeType: 'text/csv',
      buffer: Buffer.from('SKU;Description;Quantity\n000742;Bolt M6;2\n000099;Nut M6;1\n') });
    await summary(/^Labels: 3 · /);
    assert.equal(await page.inputValue('#lbl42 .lbl-table tbody tr[data-row="0"] input'), '000742');
    assert.equal(await page.inputValue('#lbl42 .lbl-table tbody tr[data-row="1"] input'), '000099');
    assert.equal(await page.getAttribute('#lbl42 .lbl-numbering', 'aria-pressed'), 'false');
    await page.waitForSelector('#lbl42 .lbl-copies-column');
    // A pasted list with an empty code: the label is outlined on the sheet, the row is marked, the status names it.
    await page.click('#lbl42 .lbl-paste-toggle');
    await page.fill('#lbl42 .lbl-paste', 'SKU\tDescription\tQuantity\n000742\tBolt\t1\n\tNo code\t1\n');
    await page.click('#lbl42 .lbl-use-paste');
    await summary(/^Labels: 2 · /);
    await view(2);
    await page.waitForSelector('#lbl42 .lbl-problems-button:not([hidden])');
    await page.waitForSelector('#lbl42 .lbl-table tr.problem[data-row="1"]');
    await page.waitForSelector('#lbl42 .lbl-check-box.bad');
    assert.ok(await page.locator('#lbl42 .lbl-place.problem').count() >= 1, 'the problem label is outlined on the sheet');
    await page.click('#lbl42 .lbl-problems-button');
    assert.match(await page.textContent('.menu'), /Label 2, row 3: /);
    await page.keyboard.press('Escape');
    await page.fill('#lbl42 .lbl-table tbody tr[data-row="1"] input', '000743');
    await page.waitForSelector('#lbl42 .lbl-problems-button[hidden]', { state: 'attached' });
    assert.equal(await page.locator('#lbl42 .lbl-place.problem').count(), 0);

    // Print: a test sheet, nudges kept for this viewer, the PDF.
    await page.click('#lbl42 .lbl-print-button');
    const test = await downloadBytes(() => page.click('.lbl-print-dialog .lbl-test'));
    assert.equal(test.name, 'Stock items with Data Matrix-test-sheet.pdf');
    assert.equal(test.bytes.subarray(0, 4).toString(), '%PDF');
    await page.click('.lbl-print-dialog .lbl-nudge.next');
    await page.click('.lbl-print-dialog .lbl-nudge.down');
    await page.click('.lbl-print-dialog .lbl-nudge.down');
    assert.equal(await page.textContent('.lbl-print-dialog .lbl-offset'), 'Shift: across +0.5 mm, down +1 mm');
    assert.deepEqual(JSON.parse(await page.evaluate(() => localStorage.getItem('off42.lbl42.calibration'))), { offsetX: 0.5, offsetY: 1 });
    const pdf = await downloadBytes(() => page.click('.lbl-print-dialog .lbl-pdf'));
    assert.equal(pdf.name, 'Stock items with Data Matrix.pdf');
    assert.equal(pdf.bytes.subarray(0, 4).toString(), '%PDF');
    await page.keyboard.press('Escape');
    // Download saves the .lbl42: the list as written, the skipped place, the correction and the edited text.
    const saved = await downloadBytes(() => fileSave(page, 'lbl42'));
    assert.equal(saved.name, 'Stock items with Data Matrix.lbl42');
    const json = JSON.parse(saved.bytes.toString());
    assert.deepEqual(json.data.rows.map((row) => row[0]), ['000742', '000743']);
    assert.deepEqual(json.output.used, [0]);
    assert.deepEqual([json.output.calibration.offsetX, json.output.calibration.offsetY], [0.5, 1]);
    assert.equal(json.elements.find((e) => e.id === 'e3').content, 'Item {Description}');
    assert.ok(!json.elements.some((e) => e.type === 'star'), 'the deleted star is gone');
    await page.waitForSelector('#lbl42 .save-state:text-is("Saved")');

    // Another sheet: the pack search in Change sheet… lays the template out for it (one Undo step).
    await page.click('#lbl42 .lbl-change-sheet');
    await page.fill('.lbl-sheet-dialog input[type="search"]', 'zzzz');
    await page.waitForSelector('.lbl-sheet-dialog .lbl-empty');
    await page.fill('.lbl-sheet-dialog input[type="search"]', '01284');
    await page.click('.lbl-sheet-dialog .lbl-stock-row[data-stock="apli-01284"]');
    await page.waitForFunction(() => /APLI 01284/.test(document.querySelector('#lbl42 .lbl-stock-info')?.textContent ?? ''));
    await undo();
    await page.waitForFunction(() => /APLI 01212/.test(document.querySelector('#lbl42 .lbl-stock-info')?.textContent ?? ''));

    // Label printer: the roll in feed order and a printer command file per printer language.
    await page.click('#lbl42 .lbl-switch button:nth-child(2)');
    await summary(/^Labels: 2 · on the roll$/);
    await page.waitForFunction(() => document.querySelectorAll('#lbl42 .lbl-roll-label img').length === 2);
    assert.equal(await page.textContent('#lbl42 .lbl-view [role="radio"]:nth-child(2)'), 'Roll');
    assert.equal(await page.locator('#lbl42 .lbl-printer option').count(), 6);
    await page.click('#lbl42 .lbl-print-button');
    const zpl = await downloadBytes(() => page.click('.lbl-print-dialog .lbl-printer-file'));
    assert.equal(zpl.name, 'Stock items with Data Matrix.zpl');
    assert.match(zpl.bytes.toString(), /^\^XA/);
    await page.keyboard.press('Escape');
    await page.selectOption('#lbl42 .lbl-printer', 'tsc-te200-203');
    const tspl = await downloadBytes(() => menu('lbl42', ['Print…', 'Save printer file']));
    assert.equal(tspl.name, 'Stock items with Data Matrix.tspl');
    assert.ok(tspl.bytes.length > 100);
    await page.selectOption('#lbl42 .lbl-printer', 'brother-ql800-300');
    await page.waitForSelector('#lbl42 .lbl-media');
    await shoot(page, '12-lbl42-roll');

    // Close (the roll switch is not downloaded: the frame asks), then the saved file reopens as it was.
    await menu('lbl42', ['File', 'Close']);
    await page.click('#confirm-ok');
    await page.waitForSelector('#lbl42 .home:not([hidden])');
    await open('lbl42', 'shelf.lbl42', saved.bytes);
    await opened('lbl42', 'shelf.lbl42');
    await summary(/^Labels: 2 · sheets: 1 · skipped: 1 · free left: 21$/);
    await view(2);
    await page.waitForSelector('#lbl42 .lbl-sheet img');
    assert.equal(await page.locator('#lbl42 .lbl-place.used').count(), 1);
    assert.equal(await page.inputValue('#lbl42 .lbl-skip'), '1');
    await view(1);
    await page.click('#lbl42 .lbl-layer[data-element="e3"]');
    assert.equal(await page.inputValue('#lbl42 .lbl-content'), 'Item {Description}');
    await menu('lbl42', ['File', 'Close']);
    await page.waitForSelector('#lbl42 .home:not([hidden])');
  });

  await step('LBL42: Chinese, Korean, Arabic, Thai and Devanagari text fetches the Noto fallback per script; no missing-letter problem', async () => {
    await go('lbl42');
    await page.waitForSelector('#lbl42 .home:not([hidden])');
    const fetched = [];
    const listen = (response) => { if (response.url().includes('/fonts/scripts/')) fetched.push([response.url().split('/').pop(), response.status()]); };
    page.on('response', listen);
    // The templates are behind From Template….
    await page.click('#lbl42 .home-template');
    await page.click('#lbl42 .lbl-home-target [role="radio"]:nth-child(1)');
    await page.click('#lbl42 .lbl-card[data-template="names"]');
    await page.waitForSelector('#lbl42 .lbl-canvas.big .lbl-art-image');
    const text = await page.locator('#lbl42 .lbl-layer').evaluateAll((rows) => rows.map((r) => r.dataset.element));
    let found = false;
    for (const id of text) {
      await page.click(`#lbl42 .lbl-layer[data-element="${id}"]`);
      if (await page.locator('#lbl42 .lbl-content').count()) { found = true; break; }
    }
    assert.ok(found, 'the template has a text element');
    const image = await page.getAttribute('#lbl42 .lbl-canvas.big .lbl-art-image', 'src');
    await page.fill('#lbl42 .lbl-content', '東京 한국 عربي ไทย हिन्दी');
    // The label is drawn again only after the fonts for its text are registered, so that drawing is final.
    await page.waitForFunction((src) => document.querySelector('#lbl42 .lbl-canvas.big .lbl-art-image')?.getAttribute('src') !== src,
      image, { timeout: 60_000 });
    await page.click('#lbl42 .lbl-view [role="radio"]:nth-child(2)');
    await page.waitForSelector('#lbl42 .lbl-sheet img');
    assert.ok(await page.locator('#lbl42 .lbl-problems-button').isHidden(), await page.textContent('#lbl42 .lbl-check-box'));
    assert.ok(!(await page.locator('#lbl42 .lbl-check-box').getAttribute('class')).includes('bad'), await page.textContent('#lbl42 .lbl-check-box'));
    page.off('response', listen);
    assert.deepEqual(fetched.map(([name]) => name).sort(), ['NotoSansArabic-Regular.ttf', 'NotoSansDevanagari-Regular.ttf',
      'NotoSansKR-Regular.ttf', 'NotoSansSC-Regular.ttf', 'NotoSansThai-Regular.ttf']);
    assert.ok(fetched.every(([, status]) => status === 200), JSON.stringify(fetched));
    await menu('lbl42', ['File', 'Close']);
    await page.click('#confirm-ok');
    await page.waitForSelector('#lbl42 .home:not([hidden])');
  });

  await step('PDF ▸ Sign: six handwritten variants, pen and ink, new variants, the live stamp editor; the old signatures path opens PDF', async () => {
    await page.goto(`${app}#signatures`);
    await ready(page);
    assert.match(new URL(page.url()).pathname, /^\/app\/[^/]+\/pdf\/$/);
    assert.equal(new URL(page.url()).hash, '');
    assert.ok(await page.locator('#pdf').isVisible());
    await page.goto(`${app}en/signatures/`);
    await ready(page);
    assert.equal(new URL(page.url()).pathname, '/app/en/pdf/');
    await open('pdf', 'multi-page.pdf');
    await opened('pdf', 'multi-page.pdf');
    await pdfPages(5);
    await menu('pdf', ['Insert', 'Sign…']);
    const marks = page.locator('.marks-dialog');
    await marks.locator('input[autocomplete="name"]').fill('Demo Writer');
    await page.waitForFunction(() => document.querySelectorAll('.marks-dialog .marks-grid .marks-tile img').length === 6);
    const first = () => page.getAttribute('.marks-dialog .marks-grid .marks-tile img', 'src');
    const before = await first();
    await marks.locator('.marks-inks button').nth(4).click();
    await page.waitForFunction((src) => {
      const img = document.querySelector('.marks-dialog .marks-grid .marks-tile img');
      return img && img.getAttribute('src') !== src;
    }, before);
    const inked = await first();
    await marks.locator('button:has-text("New variants")').click();
    await page.waitForFunction((src) => {
      const imgs = document.querySelectorAll('.marks-dialog .marks-grid .marks-tile img');
      return imgs.length === 6 && imgs[0].getAttribute('src') !== src;
    }, inked);
    await shoot(page, '14-pdf-signature');
    await marks.locator('.marks-grid .marks-tile').nth(2).click();
    await marks.locator('.pill-button:has-text("Insert")').click();
    await waitBoxes(0, 1);
    // The stamp editor: a field change redraws the preview; the impression is inserted on the page.
    await menu('pdf', ['Insert', 'Stamp…']);
    await page.waitForSelector('.marks-dialog .marks-paper.stamp img');
    const stamp = await page.getAttribute('.marks-dialog .marks-paper.stamp img', 'src');
    await marks.locator('.fields-stack input, .fields-stack textarea').first().fill('OFF42 TEST');
    await page.waitForFunction((src) => document.querySelector('.marks-dialog .marks-paper.stamp img')?.getAttribute('src') !== src, stamp);
    await shoot(page, '15-pdf-stamp');
    await page.waitForFunction(() => !document.querySelector('.marks-dialog .pill-button')?.disabled);
    await marks.locator('.pill-button:has-text("Insert")').click();
    await waitBoxes(0, 2);
    const saved = await downloadBytes(() => fileSave(page, 'pdf'));
    assert.equal(subtypes(saved.bytes, 'Stamp'), 2);
    await menu('pdf', ['File', 'Close']);
  });

  await step('SCN42 assistant consent, private scan counts, validated page moves and reordered PDF export', async () => {
    const scanner = await newPage({serviceWorkers:'block'});
    try { await checkScanAssistant(scanner,{app, ready, driver, fixtures}); }
    finally { await scanner.context().close(); }
  });

  await step('utility assistants configure and export LBL42 sheets, printer files and .lbl42 files; the PDF assistant signs and stamps', async () => {
    const utility = await newPage();
    try { await checkUtilityChats(utility,{app, ready, driver}); }
    finally { await utility.context().close(); }
  });

  await step('document chat writes a poem, remembers a follow-up, and clears history for a new file or withdrawn consent', async () => {
    const doc = await newPage();
    try { await checkDocumentChat(doc, { app, ready, shoot }); }
    finally { await doc.context().close(); }
  });

  await step('assistant embeds a picture, credit and Word table, then Undo, Redo and reopening preserve the result', async () => {
    const doc = await newPage();
    try { await checkAssistantObjects(doc, {app, ready, fixtures, driver}); }
    finally { await doc.context().close(); }
  });

  for (const [name, check] of [
    ['image chat rotates and flips every pixel, exports PNG and reopens it', checkImageChat],
    ['PDF chat rotates only the selected page and exports all three pages', checkPdfChat],
    ['presentation chat edits slide text and notes, adds slides and preserves imported pictures in PPTX', checkSlideChat],
  ]) await step(name, async () => {
    const tab = await newPage();
    try { await check(tab, {app,ready,driver,fixtures}); }
    finally { await tab.context().close(); }
  });

  await step('assistant consent, local tools, formula export and one Undo for a multi-turn edit', async () => {
    await page.goto(app+'en/spreadsheets/');
    await ready(page);
    let apiCalls=0, modelTurns=0;
    await page.route('**/api/assistant',async route=>{
      apiCalls++;
      if(route.request().method()==='GET')return route.fulfill({json:{sitekey:'fixture'}});
      const data=route.request().postDataJSON();
      let reply;
      if(!data.continuation){
        assert.equal(data.challenge,'fixture-token');assert.equal(data.kind,'spreadsheet');
        const initial=JSON.parse(data.context);
        assert.equal(initial.selection,'A1');
        assert.ok(initial.near_selection.some(cell=>cell.address==='A1'));
        assert.ok(Buffer.byteLength(data.context)<8192);
        reply={continuation:'one',commands:[{id:'1',name:'set_cells',args:{range:'A1',values:[[4]]}}]};
      }else if(data.continuation==='one'){
        reply={continuation:'two',commands:[{id:'2',name:'set_cells',args:{range:'B1',values:[['=A1*3']]}}]};
      }else{assert.equal(data.continuation,'two');reply={text:'Completed.'};}
      modelTurns++;
      return route.fulfill({json:reply});
    });
    await page.route('**/app/challenge/?*',route=>route.fulfill({contentType:'text/html',body:'<script>parent.postMessage({off42Challenge:"fixture-token"},location.origin)</script>'}));
    await page.click('#spreadsheets .home-new');
    await checkChatButton(page, 'spreadsheets');
    await page.getByRole('button',{name:'File assistant',exact:true}).click();
    assert.equal(apiCalls,0,'no assistant requests before consent');
    await page.getByRole('button',{name:'Agree and continue'}).click();
    await page.locator('.assistant-dialog[open] textarea').fill('Fill A1 and calculate B1');
    await page.getByRole('button',{name:'Send',exact:true}).click();
    await page.waitForSelector('.assistant-dialog[open] [role="status"]:text-is("Completed.")');
    assert.equal(modelTurns,3);
    await page.getByRole('button',{name:'Close assistant'}).click();
    await page.waitForSelector('#spreadsheets td:text-is("12")');
    const saved=await downloadBytes(()=>fileSave(page, 'spreadsheets'));
    assert.equal(saved.name,'Untitled spreadsheet.xlsx');
    await page.locator('#spreadsheets .bar-tools button[title^="Undo"]').click();
    await page.waitForFunction(()=>![...document.querySelectorAll('#spreadsheets td')].some(c=>['4','12'].includes(c.textContent)));
    await page.getByRole('button',{name:'File assistant',exact:true}).click();
    await page.getByRole('button',{name:'Withdraw consent'}).click();
    assert.equal(await page.locator('.assistant-dialog[open] form').isHidden(),true);
    await page.getByRole('button',{name:'Close assistant'}).click();
    await page.unrouteAll();
  });

  await step('two editors, a reload and renewed consent share one daily spending ID', async () => {
    const doc = await newPage();
    const context = doc.context();
    try {
      const sheet = await context.newPage();
      const ids = [];
      await context.route('**/api/assistant', route => {
        if (route.request().method() === 'GET') return route.fulfill({json:{sitekey:'fixture'}});
        ids.push(route.request().postDataJSON().id);
        return route.fulfill({json:{text:'Completed.'}});
      });
      await context.route('**/app/challenge/?*', route => route.fulfill({
        contentType:'text/html', body:'<script>parent.postMessage({off42Challenge:"fixture"},location.origin)</script>',
      }));
      async function openEditor(tab, kind) {
        await tab.goto(app+'en/'+kind+'/');
        await ready(tab);
        await tab.click('#'+kind+' .home-new');
        await tab.getByRole('button',{name:'File assistant',exact:true}).click();
      }
      async function submit(tab) {
        await tab.locator('.assistant-dialog[open] textarea').fill('Summarise the selection');
        await tab.getByRole('button',{name:'Send',exact:true}).click();
        await tab.waitForSelector('.assistant-dialog[open] [role="status"]:text-is("Completed.")');
      }
      await Promise.all([openEditor(doc,'documents'),openEditor(sheet,'spreadsheets')]);
      assert.equal(await doc.evaluate(() => localStorage.getItem('off42.assistant.id')),null);
      await doc.getByRole('button',{name:'Agree and continue'}).click();
      await Promise.all([submit(doc),submit(sheet)]);
      await doc.getByRole('button',{name:'Withdraw consent'}).click();
      await sheet.getByRole('button',{name:'Agree and continue'}).waitFor();
      await openEditor(sheet,'spreadsheets');
      await sheet.getByRole('button',{name:'Agree and continue'}).click();
      await submit(sheet);
      assert.equal(ids.length,3);
      assert.match(ids[0],/^[0-9a-f-]{36}$/);
      assert.equal(new Set(ids).size,1);
    } finally { await context.close(); }
  });

  await step('direct presentation entry: author two slides, download and reopen the PPTX', async () => {
    await page.goto(app+'ru/presentations/');
    await ready(page);
    await page.click('#presentations .home-new');
    await page.waitForSelector('#presentations .slide-svg-host .slide-prompt');
    const type = async (text) => {
      const box = await page.locator('#presentations .slide-svg-host g[data-object]:has(.slide-prompt)').first().getAttribute('data-object');
      await page.locator(`#presentations .kit-box[data-id="${box}"]`).dblclick();
      await page.locator('#presentations .slide-text-editor').waitFor();
      await page.keyboard.type(text);
      await page.keyboard.press('Escape');
      await page.locator('#presentations .slide-text-editor').waitFor({state:'detached'});
    };
    await type('Отчёт');
    await type('Выручка и расходы');
    await page.getByRole('textbox',{name:'Заметки докладчика'}).fill('Показать итоги.');
    await page.getByRole('button',{name:'Добавить слайд',exact:true}).click();
    // Slide ▾ opens the layout thumbnails (a popover, not a menu).
    await page.locator('dialog.slide-layout-popover[open] .slide-layout-choice:has-text("Заголовок и текст")').click();
    await page.waitForFunction(() => document.querySelectorAll('#presentations .thumb').length === 2);
    await type('Итоги');
    await shoot(page,'presentation-create-ru');
    const deck=await downloadBytes(()=>fileSave(page, 'presentations'));
    await open('presentations',deck.name,deck.bytes);
    await slideHeading(page, 'Отчёт');
    await page.waitForSelector('#presentations .slide-svg-host span:text-is("Выручка и расходы")');
    assert.equal(await page.inputValue('#presentations .notes-text'),'Показать итоги.');
    assert.equal(await page.locator('#presentations .thumb').count(),2);
  });

  await step('image editor: rotate a landscape image, undo and reopen the exported JPEG', async () => {
    await page.goto(app+'ru/images/');
    await ready(page);
    await open('images','landscape.jpg',readFileSync(join(root,'test/fixtures/landscape.jpg')));
    await page.waitForSelector('#images .image-canvas');
    assert.equal(await page.textContent('#images .image-dimensions'),'1200 × 630');
    await page.getByRole('button',{name:'Повернуть по часовой стрелке'}).click();
    await page.waitForSelector('#images .image-dimensions:text-is("630 × 1200")');
    await page.getByRole('button',{name:'Отменить',exact:true}).click();
    await page.waitForSelector('#images .image-dimensions:text-is("1200 × 630")');
    await page.getByRole('button',{name:'Повторить',exact:true}).click();
    await page.waitForSelector('#images .image-dimensions:text-is("630 × 1200")');
    await page.getByRole('button',{name:'Повернуть влево',exact:true}).click();
    await page.waitForSelector('#images .image-dimensions:text-is("1200 × 630")');
    await page.getByRole('button',{name:'Отразить по вертикали',exact:true}).click();
    await page.getByRole('button',{name:'Повернуть по часовой стрелке',exact:true}).click();
    await page.waitForSelector('#images .image-dimensions:text-is("630 × 1200")');
    await shoot(page,'image-editor-ru');
    const jpg=await downloadBytes(()=>fileSave(page, 'images'));
    await open('images',jpg.name,jpg.bytes);
    await page.waitForSelector('#images .image-dimensions:text-is("630 × 1200")');
  });

  for (const [name, check, options] of [
    ['documents: Word review (show, accept, reject, Track Changes off), find and replace, size, colour, highlight, strikethrough, table cells and structure, new table, picture, signature, page setup, Undo/Redo, DOCX reopened', checkDocumentEditor, {}],
    ['images: zoom, crop frame and presets, resize, live adjustments, every markup tool, signature, full Undo/Redo, PNG/JPEG reopened', checkImageEditor, {}],
    ['images: several pictures in the filmstrip, each with its own history, keyboard navigation, closing one', checkImageFilmstrip, {}],
    ['images on a phone: overlay inspector, tool strip within the screen, drawing with the pen', checkImagePhone,
      { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true }],
    ['images: provenance badge and Info rows for C2PA (valid, tampered, AI edit, capture), IPTC, Stable Diffusion, camera EXIF, no metadata; re-encoded download', checkImageProvenance, {}],
    ['frame: Open/Save/Save As through the File System Access API write into the chosen files (mocked pickers)', checkSaveInPlace, {}],
    ['documents: dragging a margin on the ruler is one Undo step (guide and tooltip while dragging)', checkRulerDrag, {}],
    ['documents: ruler indent triangles and left tab stops (click adds, drag moves, off removes), one Undo step each', checkRulerIndents, {}],
    ['spreadsheets: inspector Number tab (decimal places, thousands separator, format code), one Undo step each', checkNumberTab, {}],
    ['documents and spreadsheets: From Template… builds the chosen template and opens it with live content', checkTemplates, {}],
    ['status bar: zoom −/slider/+/fit, DOC42 page count (Pages view only) and proofing language', checkStatusBar, {}],
    ['presentations: Slide ▾ adds a slide from the layout thumbnails; ▶ Play from the current slide, its menu', checkSlideToolbar, {}],
    ['scans: PDF pages are rendered as thumbnails', checkScanThumbnails, {}],
  ]) await step(name, async () => {
    const tab = await newPage(options);
    try { await check(tab, { app, ready, driver }); }
    finally { await tab.context().close(); }
  });

  await step('German from ?lang=: no English before the catalog, translated shell; the language menu switches', async () => {
    // First visit without a service-worker cache: the German catalog must actually wait for the held request.
    const page = await newPage({serviceWorkers: 'block'});
    let release;
    const held = new Promise((resolve) => (release = resolve));
    await page.route(/\/assets\/de-[\w-]+\.js$/, async (route) => {
      await held;
      await route.continue();
    });
    await page.goto(`${app}de/pdf/`);
    await page.waitForSelector('#splash');
    await page.waitForTimeout(300);
    assert.equal(await page.textContent('#splash-text'), '');
    assert.ok(await page.locator('#app').isHidden());
    release();
    assert.equal((await ready(page)).text, 'Die OFF42-Engine wird geladen… 100 %');
    await page.unrouteAll();
    assert.equal(await page.getAttribute('html', 'lang'), 'de');
    await page.waitForSelector('#pdf .menu-button');
    assert.equal(await page.textContent('#pdf .home-heading'), 'Zuletzt verwendet');
    assert.notEqual(await page.textContent('#pdf .home-open > span'), 'Open File…');
    await page.click('#pdf .menu-button');
    assert.equal(await page.textContent('#drawer .drawer-app[data-app="documents"]'), 'Dokumente');
    assert.notEqual(await page.textContent('#drawer-download'), 'Download for Mac, Windows, Linux');
    await page.keyboard.press('Escape');
    // The language is chosen in the settings popover.
    await page.click('#pdf .settings-button');
    const languages = page.locator('dialog.settings-popover[open] select.settings-language');
    assert.equal(await languages.inputValue(), 'de');
    await Promise.all([page.waitForURL(/\/app\/fr\//), languages.selectOption('fr')]);
    await ready(page);
    assert.equal(await page.getAttribute('html', 'lang'), 'fr');
    assert.match(page.url(), /\/pdf\/$/, 'the app survives a language change');
    await driver(page).open('documents', 'sample.md');
    await page.waitForSelector('#documents .menubar-item:text-is("Fichier")');
    await page.context().close();
  });

  await step('Arabic is right-to-left (drawer, bar, menus); the old labels path opens LBL42 with Russian templates; Russian stamp names come from the cores', async () => {
    await page.goto(`${app}ar/documents/`);
    await ready(page);
    assert.equal(await page.getAttribute('html', 'dir'), 'rtl');
    assert.ok((await page.locator('#documents .home-side').boundingBox()).x > 1100, 'the left column of the start window is at the right');
    await page.click('#documents .menu-button');
    const drawer = await page.locator('#drawer').boundingBox();
    assert.ok(drawer.x + drawer.width > 1430 && drawer.x > 1000, `the drawer slides in from the right ${JSON.stringify(drawer)}`);
    await page.keyboard.press('Escape');
    await open('spreadsheets', 'sample.csv');
    await opened('spreadsheets', 'sample.csv');
    const file = await page.locator('#spreadsheets .menubar-item >> nth=0').boundingBox();
    const view = await page.locator('#spreadsheets .menubar-item >> nth=1').boundingBox();
    assert.ok(file.x > view.x, 'menus run right to left');
    await page.locator('#spreadsheets .menubar-item >> nth=0').click();
    const list = await page.locator('.menu').boundingBox();
    assert.ok(Math.abs(list.x + list.width - (file.x + file.width)) < 2, 'the menu is aligned to the right edge of its title');
    await page.keyboard.press('Escape');
    await shoot(page, '15-arabic-rtl');
    // The former labels path opens LBL42; its templates come from the core in Russian.
    await page.goto(`${app}ru/labels/`);
    await ready(page);
    assert.equal(new URL(page.url()).pathname, '/app/ru/lbl42/');
    assert.equal(await page.textContent('#lbl42 .home-template > span'), 'Из шаблона…');
    await page.click('#lbl42 .home-template');
    await page.waitForSelector('#lbl42 .lbl-card[data-template="stock-items"] .lbl-card-title');
    assert.equal(await page.textContent('#lbl42 .lbl-cat[data-shelf="pro"]'), 'Склад и производство');
    assert.equal(await page.textContent('#lbl42 .lbl-card[data-template="stock-items"] .lbl-card-title'), 'Склад: артикул и Data Matrix');
    // Stamp templates in the PDF editor's Sign dialog come from the core in Russian.
    await page.goto(`${app}ru/pdf/`);
    await ready(page);
    await open('pdf', 'multi-page.pdf');
    await opened('pdf', 'multi-page.pdf');
    await page.click('#pdf .pdf-sign-button');
    await page.locator('.marks-head button').nth(2).click();
    await page.waitForSelector('.marks-dialog .marks-paper.stamp img');
    assert.match(await page.textContent('.marks-dialog .marks-settings select option'), /[а-яё]/i);
    await page.keyboard.press('Escape');
    await page.context().close();
  });

  await step('browser language is the default (zh-TW → Traditional Chinese)', async () => {
    const zh = await newPage({ locale: 'zh-TW' });
    await zh.goto(app);
    await ready(zh);
    assert.equal(await zh.getAttribute('html', 'lang'), 'zh-Hant');
    await zh.context().close();
  });

  await step('dark theme follows the system: dark chrome, white paper and slide; Settings ▸ Light overrides it and is kept', async () => {
    const dark = await newPage({ colorScheme: 'dark' });
    await dark.goto(`${app}en/presentations/`);
    await ready(dark);
    const look = () => dark.evaluate(() => {
      const style = (selector) => getComputedStyle(document.querySelector(selector));
      return { body: style('body').backgroundColor, side: style('#presentations .home-side').backgroundColor,
        title: style('#presentations .app-title h1').color, meta: document.querySelector('meta[name="theme-color"]').content };
    });
    // The start window: the mockup's dark palette (bar #262628), theme text colours.
    assert.deepEqual(await look(), { body: 'rgb(31, 31, 33)', side: 'rgb(38, 38, 40)', title: 'rgb(242, 242, 244)', meta: '#262628' });
    await shoot(dark, '16-dark-home');
    // The templates window keeps the blank slide on white paper.
    await dark.click('#presentations .home-template');
    await dark.waitForSelector('dialog.templates-window[open] .blank-sheet');
    assert.equal(await dark.evaluate(() => getComputedStyle(document.querySelector('dialog.templates-window .blank-sheet')).backgroundColor), 'rgb(255, 255, 255)');
    await dark.keyboard.press('Escape');
    await dark.setInputFiles('#file-input-presentations', join(fixtures, 'sample.pptx'));
    await dark.waitForSelector('#presentations .slide-svg-host [role="heading"]');
    assert.equal(await dark.getAttribute('#presentations .slide-svg-host .slide-bg', 'fill'), '#ffffff');
    assert.equal(await dark.evaluate(() => getComputedStyle(document.querySelector('#presentations .editor-bar')).backgroundColor), 'rgb(38, 38, 40)');
    await shoot(dark, '16-dark-presentation');
    await driver(dark).menu('presentations', ['File', 'Close']);
    // Settings ▸ Light: the chrome turns light although the system is dark, and stays light after a reload.
    await dark.click('#presentations .settings-button');
    await dark.click('dialog.settings-popover [role="radio"][aria-label="Light"]');
    const light = { body: 'rgb(255, 255, 255)', side: 'rgb(246, 246, 247)', title: 'rgb(29, 29, 31)', meta: '#f6f6f7' };
    assert.deepEqual(await look(), light);
    await dark.reload();
    await ready(dark);
    assert.deepEqual(await look(), light);
    await dark.context().close();
  });

  await step('touch workspace: resize an open tablet deck, switch overlay panels and restore the tablet layout', async () => {
    const touch = await newPage({ viewport: { width: 1024, height: 768 }, isMobile: true, hasTouch: true });
    const deck = touch.locator('#presentations');
    await touch.goto(app + 'en/presentations/');
    await ready(touch);
    await driver(touch).open('presentations', 'sample.pptx');
    await slideHeading(touch, 'Quarterly review');
    const sidebar = deck.locator('.strip-panel-toggle.sidebar');
    const inspector = deck.locator('.strip-panel-toggle.inspector');
    await inspector.tap();
    await touch.setViewportSize({ width: 375, height: 812 });
    await deck.locator('.workspace:not(.with-sidebar):not(.with-inspector)').waitFor({timeout: 3000});
    await sidebar.tap();
    await deck.locator('.workspace-sidebar .kit-thumb').nth(1).tap();
    await slideHeading(touch, 'Next steps');
    await inspector.tap();
    await deck.locator('.workspace.with-inspector:not(.with-sidebar)').waitFor();
    assert.equal(await sidebar.getAttribute('aria-pressed'), 'false');
    await touch.setViewportSize({ width: 1024, height: 768 });
    await deck.locator('.workspace.with-sidebar:not(.with-inspector)').waitFor();
    assert.equal(await inspector.getAttribute('aria-pressed'), 'false');
    assert.equal(await sidebar.getAttribute('aria-pressed'), 'true');
    assert.ok((await sidebar.boundingBox()).height >= 44, 'tablet toolbar supports touch');
    await slideHeading(touch, 'Next steps');
    await touch.context().close();
  });

  await step('touch slideshow: read slides and notes, navigate and exit on a phone and tablet', async () => {
    for (const viewport of [{ width: 375, height: 812 }, { width: 820, height: 1180 }]) {
      const touch = await newPage({ viewport, isMobile: true, hasTouch: true });
      await touch.goto(app + 'en/presentations/');
      await ready(touch);
      await driver(touch).open('presentations', 'sample.pptx');
      await slideHeading(touch, 'Quarterly review');
      for (const mode of ['Play from the first slide', 'Presenter view']) {
        const bar = touch.locator('#presentations .editor-bar');
        if (await bar.locator('.menus-button').isVisible()) await bar.locator('.menus-button').tap();
        else await bar.getByRole('menuitem', { name: 'Slide', exact: true }).tap();
        await touch.getByRole('menuitem', { name: mode, exact: true }).tap();
        const show = touch.locator('.slideshow');
        await slideHeading(touch, 'Quarterly review', '.show-slide');
        const drawing = await show.locator('.show-slide > svg').boundingBox();
        assert.ok(drawing.width >= viewport.width * 0.8, 'the current slide uses the portrait width');
        if (mode === 'Presenter view') {
          await slideHeading(touch, 'Next steps', '.show-next');
          assert.equal(await show.locator('.show-notes').textContent(), 'Thank the team.');
        }
        const previous = show.getByRole('button', { name: 'Previous slide' });
        assert.ok(await previous.isDisabled());
        await show.getByRole('button', { name: 'Next slide' }).tap();
        await slideHeading(touch, 'Next steps', '.show-slide');
        await previous.tap();
        await slideHeading(touch, 'Quarterly review', '.show-slide');
        await show.getByRole('button', { name: 'Close' }).tap();
        await show.waitFor({ state: 'detached' });
        await slideHeading(touch, 'Quarterly review');
      }
      await touch.context().close();
    }
  });

  await step('phone width: the start window stacks, one compact editor bar with a menus button holding the same commands, '
    + 'the strip scrolls, panels rise from the bottom, 44 px targets', async () => {
    const phone = await newPage({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
    const d = driver(phone);
    const fileMenu = async (action) => {
      await phone.click('#documents .menus-button');
      await phone.click(`.menu [data-action="${action}"]`);
    };
    await phone.goto(`${app}en/documents/`);
    await ready(phone);
    // The start window's left column stacks above Recent, at full width.
    const side = await phone.locator('#documents .home-side').boundingBox();
    const main = await phone.locator('#documents .home-main').boundingBox();
    assert.ok(side.x === 0 && side.width >= 389 && main.y >= side.y + side.height - 1, `left column above Recent ${JSON.stringify({ side, main })}`);
    assert.ok(await phone.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1), 'no horizontal scrolling');
    for (const selector of ['#documents .home-new', '#documents .home-open']) {
      const box = await phone.locator(selector).boundingBox();
      assert.ok(box.height >= 44, `${selector} ${JSON.stringify(box)}`);
    }
    await shoot(phone, '17-phone-home');
    await d.open('documents', 'sample.md');
    await d.opened('documents', 'sample.md');
    await phone.waitForSelector('#documents .doc-page');
    assert.ok(await phone.locator('#documents .menubar-slot').isHidden(), 'no menu bar');
    for (const selector of ['#documents .menus-button', '#documents .editor-bar .assistant-launcher', '#documents .share-button']) {
      const box = await phone.locator(selector).boundingBox();
      assert.ok(box.width >= 44 && box.height >= 44, `${selector} ${JSON.stringify(box)}`);
    }
    // The strip sits under the bar and scrolls sideways rather than folding into More.
    const bar = await phone.locator('#documents .editor-bar').boundingBox();
    const strip = await phone.locator('#documents .toolbar.strip').boundingBox();
    assert.ok(strip.y >= bar.y + bar.height - 1 && strip.width <= 391, `strip under the bar ${JSON.stringify({ bar, strip })}`);
    assert.ok(await phone.locator('#documents .strip-more').isHidden());
    assert.ok(await phone.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1), 'no horizontal scrolling');
    // The assistant rises from the bottom, within the screen.
    const chatButton = await checkChatButton(phone, 'documents');
    await chatButton.tap();
    await phone.getByRole('dialog', { name: 'File assistant' }).waitFor();
    const panel = await phone.locator('#documents .workspace-assistant').boundingBox();
    assert.ok(panel.x >= 0 && panel.x + panel.width <= 391 && panel.width >= 380 && panel.y > 844 / 3 && panel.y + panel.height <= 844,
      `assistant panel ${JSON.stringify(panel)}`);
    await phone.getByRole('button', { name: 'Close assistant' }).tap();
    await shoot(phone, '18-phone-document');
    // The menus button lists every menu under its heading.
    await phone.click('#documents .menus-button');
    const headings = await phone.locator('.menu .menu-heading').allTextContents();
    assert.deepEqual(headings.slice(0, 2), ['File', 'Edit']);
    assert.ok(headings.includes('View') && headings.includes('Help'), headings.join(', '));
    const item = await phone.locator('.menu .menu-item >> nth=0').boundingBox();
    assert.ok(item.height >= 44);
    await shoot(phone, '19-phone-menu');
    await phone.keyboard.press('Escape');
    // Save As… from that menu: the sheet fits the phone.
    await fileMenu('save_as');
    await phone.waitForSelector('dialog.save-as-dialog[open]');
    const saveDialog = await phone.locator('dialog.save-as-dialog').boundingBox();
    assert.ok(saveDialog.x >= 0 && saveDialog.x + saveDialog.width <= 391, `Save As dialog ${JSON.stringify(saveDialog)}`);
    await phone.selectOption('dialog.save-as-dialog select', 'rtf');
    const [download] = await Promise.all([phone.waitForEvent('download'), phone.click('dialog.save-as-dialog button[type="submit"]')]);
    assert.equal(download.suggestedFilename(), 'sample.rtf');
    assert.match(readFileSync(await download.path()).toString(), /^\{\\rtf/);
    const snack = await phone.locator('#snackbar').boundingBox();
    const status = await phone.locator('#documents .shell-status').boundingBox();
    assert.ok(snack.y + snack.height <= status.y + 1, `the snackbar stays above the status bar ${JSON.stringify({snack, status})}`);
    await fileMenu('close');
    if (await phone.locator('#confirm[open]').count()) await phone.click('#confirm-ok');
    await phone.waitForSelector('#documents .home:not([hidden])');
    // Back on the start window with a recent file: the search field fits.
    const search = phone.locator('#documents .home-search input[type="search"]');
    assert.ok(await search.isVisible());
    const field = await phone.locator('#documents .home-search').boundingBox();
    assert.ok(field.x >= 0 && field.x + field.width <= 391, `search field ${JSON.stringify(field)}`);
    await search.fill('no matching file');
    assert.equal(await phone.locator('#documents .recent-open').count(), 0);
    await search.fill('');
    // Spreadsheets on a phone: the snackbar clears the sheet-tab bar.
    await phone.goto(`${app}en/spreadsheets/`);
    await ready(phone);
    await d.open('spreadsheets', 'sheets.xlsx');
    await d.opened('spreadsheets', 'sheets.xlsx');
    await phone.click('#spreadsheets .menus-button');
    await phone.click('.menu [data-action="save_as"]');
    const select = phone.locator('dialog.save-as-dialog[open] select.save-as-format');
    const values = await select.evaluate((node) => [...node.options].find((o) => o.textContent === 'Sheet values as CSV')?.value);
    await select.selectOption(values);
    await Promise.all([phone.waitForEvent('download'), phone.click('dialog.save-as-dialog button[type="submit"]')]);
    await phone.waitForSelector('#snackbar:not([hidden])');
    await clearOf(phone, '#snackbar', '#spreadsheets .sheet-bar');
  });

  // The communication apps (test/comm-ui.mjs), each in a fresh browser context.
  const commPage = async (check) => {
    const p = await newPage();
    try { await check(p, { app, ready }); } finally { await p.context().close(); }
  };
  await step('EML42: .eml and .mbox open, HTML read with remote content and scripts blocked, attachments, reply all as .eml, '
    + 'search, contacts and vCard, Trash and persistence', () => commPage(checkMail));
  await step('CAL42: week view, weekly event with an alert through the sheet, Undo/Redo, month, .ics export and import, persistence',
    () => commPage(checkCalendar));
  await step('NOT42: note on the wall with tasks and tags, drag, list and search, wall archive, persistence, trash and restore',
    () => commPage(checkNotes));
  await step('COM42: Dannie ID sign-in with PKCE, terms gate, room, messages and files through the relay, call page, '
    + 'incoming call, report by email, block and unblock, Account & contacts, strict policy elsewhere, sign out',
  () => checkCalls(browser, { app, origin, ready, foreign, errors }));

  assert.deepEqual(foreign, [], 'requests outside the app origin');
  assert.deepEqual(errors, [], 'page errors');
  console.log('ok   no requests left the app origin; no page errors');
} catch (error) {
  failed = true;
  console.error(`FAIL ${error?.stack ?? error}`);
  if (errors.length) console.error(`page errors: ${errors.join('\n')}`);
} finally {
  await browser.close();
  await server.close();
}
process.exit(failed ? 1 : 0);
