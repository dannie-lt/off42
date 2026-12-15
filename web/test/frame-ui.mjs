// The shared web frame (DESIGN.md, "Web: files", "DOC42 rulers"): saving into the person's own file through the File
// System Access API (pickers mocked; Chromium's real ones need a person), and dragging a margin on DOC42's ruler as one
// Undo step. Run from ui.mjs, or standalone: node test/frame-ui.mjs [--dir dist]
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const fixtures = join(dirname(fileURLToPath(import.meta.url)), 'fixtures');

/** Fake file handles: reading returns the given bytes, writing records the data in window.__writes. */
const mockPickers = ([name, base64]) => {
  const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
  window.__writes = [];
  window.__saveAsked = 0;
  const handle = (fileName, content) => {
    const h = {
      kind: 'file', name: fileName, content,
      getFile: async () => new File([h.content], fileName),
      queryPermission: async () => 'granted',
      requestPermission: async () => 'granted',
      createWritable: async () => {
        const parts = [];
        return {
          write: async (data) => { parts.push(typeof data === 'string' ? new TextEncoder().encode(data) : new Uint8Array(await new Blob([data]).arrayBuffer())); },
          close: async () => {
            const all = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
            let at = 0;
            for (const p of parts) { all.set(p, at); at += p.length; }
            h.content = all;
            window.__writes.push({ name: fileName, size: all.length, head: new TextDecoder().decode(all.slice(0, 200)) });
          },
        };
      },
      isSameEntry: async (other) => other === h,
    };
    return h;
  };
  // Non-configurable, so a context-wide script that hides the pickers (frame.mjs) cannot remove them, whatever the order.
  Object.defineProperty(window, 'showOpenFilePicker', { value: async () => [handle(name, bytes)], configurable: false });
  Object.defineProperty(window, 'showSaveFilePicker', { configurable: false,
    value: async (options) => { window.__saveAsked++; return handle(options?.suggestedName ?? 'saved', new Uint8Array()); } });
};

export async function checkSaveInPlace(page, { app, ready }) {
  await page.addInitScript(mockPickers, ['notes.md', readFileSync(join(fixtures, 'sample.md')).toString('base64')]);
  await page.goto(app + 'en/documents/');
  await ready(page);
  // Open File… uses the browser's file picker with a handle (no <input> chooser).
  await page.click('#documents .home-open');
  await page.waitForFunction(() => document.querySelector('#documents .file-name')?.value === 'notes');
  const first = page.locator('#documents .doc-page :is([data-para], .md-block)').first();
  await first.click();
  await first.evaluate((node) => { const s = document.getSelection(); s.selectAllChildren(node); s.collapseToEnd(); });
  await page.keyboard.type(' SAVED-IN-PLACE');
  await page.waitForSelector('#documents .file-state[data-state="dirty"]');
  // File ▸ Save (worded "Save", not "Download") writes into the same file: no download, no Save dialog.
  await page.locator('#documents .menubar-item').first().click();
  assert.equal(await page.textContent('.menu [data-action="download"] .menu-label'), 'Save');
  let downloaded = false;
  page.once('download', () => { downloaded = true; });
  await page.click('.menu [data-action="download"]');
  await page.waitForFunction(() => window.__writes.length === 1);
  const [write] = await page.evaluate(() => window.__writes);
  assert.equal(write.name, 'notes.md');
  assert.match(write.head, /SAVED-IN-PLACE/);
  assert.equal(await page.evaluate(() => window.__saveAsked), 0, 'no Save dialog for the open file');
  assert.equal(downloaded, false);
  // The status bar owns the file state: dot, "Saved to file", the name and where it is.
  await page.waitForSelector('#documents .file-state[data-state="saved"]');
  assert.match(await page.textContent('#documents .file-state'), /Saved to file.*notes.*on this computer/);
  // Save As… to Word: the browser's Save dialog is asked once, and the Word file is written there.
  await page.locator('#documents .menubar-item').first().click();
  await page.click('.menu [data-action="save_as"]');
  await page.waitForSelector('dialog.save-as-dialog[open]');
  assert.equal(await page.textContent('dialog.save-as-dialog button[type="submit"]'), 'Save');
  await page.selectOption('dialog.save-as-dialog select', 'docx');
  await page.click('dialog.save-as-dialog button[type="submit"]');
  await page.waitForFunction(() => window.__writes.length === 2);
  const second = (await page.evaluate(() => window.__writes))[1];
  assert.equal(second.name, 'notes.docx');
  assert.equal(second.head.slice(0, 2), 'PK');
  assert.equal(await page.evaluate(() => window.__saveAsked), 1);
}

export async function checkRulerDrag(page, { app, ready }) {
  await page.goto(app + 'en/documents/');
  await ready(page);
  await page.click('#documents .home-new');
  const marker = page.locator('#documents .doc-ruler.h .doc-ruler-marker.marginLeftMm');
  await marker.waitFor();
  const left = async () => (await marker.boundingBox()).x;
  const before = await left();
  const box = await marker.boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 40, box.y + box.height / 2, { steps: 6 });
  // While dragging: a dashed guide across the page and the value in a tooltip.
  assert.ok(await page.locator('#documents .doc-ruler-guide.v').isVisible());
  assert.match(await page.textContent('#documents .doc-ruler-tip'), /^Left: \d+([.,]\d+)? (cm|in)$/);
  await page.mouse.up();
  await page.waitForFunction(() => !document.querySelector('#documents .bar-tools button[aria-label^="Undo"]').disabled);
  const moved = await left();
  assert.ok(moved > before + 30, `the left margin moved (${before} → ${moved})`);
  assert.ok(await page.locator('#documents .doc-ruler-guide').isHidden());
  // One Undo step restores the margin; Redo applies it again.
  await page.click('#documents .bar-tools button[aria-label^="Undo"]');
  await page.waitForFunction((x) => Math.abs(document.querySelector('#documents .doc-ruler.h .doc-ruler-marker.marginLeftMm').getBoundingClientRect().x - x) < 1, before);
  assert.ok(await page.locator('#documents .bar-tools button[aria-label^="Undo"]').isDisabled(), 'the drag was one step');
  await page.click('#documents .bar-tools button[aria-label^="Redo"]');
  await page.waitForFunction((x) => Math.abs(document.querySelector('#documents .doc-ruler.h .doc-ruler-marker.marginLeftMm').getBoundingClientRect().x - x) < 1, moved);
}

/**
 * DOC42 ruler paragraph markers: the left, first-line and right indent triangles and left tab stops (click adds, drag
 * moves, dragging off removes) act on the selected paragraphs, each change one Undo step, with guide and tooltip.
 */
export async function checkRulerIndents(page, { app, ready }) {
  await page.goto(app + 'en/documents/');
  await ready(page);
  await page.click('#documents .home-new');
  await page.waitForSelector('#documents .doc-page');
  await page.click('#documents .doc-page');
  await page.keyboard.type('First paragraph with enough words to wrap onto a second line when the indents are large enough to matter here.');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Second paragraph.');
  // Both paragraphs selected (after the typing has reached the engine).
  await page.waitForFunction(() => document.querySelector('#documents .doc-page').textContent.endsWith('Second paragraph.'));
  await page.waitForTimeout(300);
  await page.keyboard.press('ControlOrMeta+a');
  const undo = '#documents .bar-tools button[aria-label^="Undo"]';
  const redo = '#documents .bar-tools button[aria-label^="Redo"]';
  const ruler = '#documents .doc-ruler.h';
  const style = (i, prop) => page.evaluate(([i, p]) => parseFloat(getComputedStyle(document.querySelectorAll('#documents .doc-page [data-para]')[i])[p]) || 0, [i, prop]);
  // The ruler replaces tab buttons during layout. Find and measure the live
  // marker in the same frame so a detached button cannot yield a null box.
  const rulerBox = async (selector) => {
    const handle = await page.waitForFunction((s) => {
      const rect = document.querySelector(s)?.getBoundingClientRect();
      return rect?.width && rect.height ? rect.toJSON() : null;
    }, selector, { timeout: 10_000 });
    try { return await handle.jsonValue(); }
    finally { await handle.dispose(); }
  };
  const drag = async (selector, dx, dy = 0, check) => {
    const box = await rulerBox(selector);
    const x = box.x + box.width / 2, y = box.y + box.height / 2;
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + dx, y + dy, { steps: 6 });
    if (check) await check();
    await page.mouse.up();
  };
  const settle = (fn, label, arg = null) => page.waitForFunction(fn, arg, { timeout: 10_000 }).catch(() => { throw new Error(`timed out: ${label}`); });
  await page.waitForSelector(`${ruler} .doc-ruler-indent.left:not([hidden])`);
  // Left indent: both paragraphs move; the dashed guide and tooltip show while dragging.
  await drag(`${ruler} .doc-ruler-indent.left`, 60, 0, async () => {
    assert.ok(await page.locator('#documents .doc-ruler-guide.v').isVisible());
    assert.match(await page.textContent('#documents .doc-ruler-tip'), /^Left indent: \d+([.,]\d+)? (cm|in)$/);
  });
  await settle(() => [...document.querySelectorAll('#documents .doc-page [data-para]')].every((n) => parseFloat(getComputedStyle(n).marginInlineStart) > 50), 'left indent');
  const left = await style(1, 'marginInlineStart');
  // As on the Mac's ruler the first line keeps its place when the left indent moves: a hanging indent of −left.
  assert.ok(Math.abs(await style(0, 'textIndent') + left) < 1, 'the first line stayed at the margin');
  // First line: dragged right, still hanging (negative text-indent); the left indent stays.
  await drag(`${ruler} .doc-ruler-indent.first`, 30);
  await settle((l) => { const v = parseFloat(getComputedStyle(document.querySelector('#documents .doc-page [data-para]')).textIndent); return v > -l + 20 && v < 0; }, 'first line', left);
  assert.equal(await style(1, 'marginInlineStart'), left);
  // Right indent.
  await drag(`${ruler} .doc-ruler-indent.right`, -50);
  await settle(() => parseFloat(getComputedStyle(document.querySelector('#documents .doc-page [data-para]')).marginInlineEnd) > 30, 'right indent');
  // A click on the ruler adds a left tab stop; dragging moves it; dragging it off the ruler removes it.
  const bar = await page.locator(`${ruler} .doc-ruler-bar`).boundingBox();
  await page.mouse.click(bar.x + bar.width / 2, bar.y + bar.height / 2);
  await page.waitForSelector(`${ruler} .doc-ruler-tab:not(.new)`);
  assert.equal(await page.locator(`${ruler} .doc-ruler-tab`).count(), 1);
  const before = (await rulerBox(`${ruler} .doc-ruler-tab`)).x;
  await drag(`${ruler} .doc-ruler-tab`, 40);
  await settle((x) => { const t = document.querySelector('#documents .doc-ruler.h .doc-ruler-tab'); return t && t.getBoundingClientRect().x > x + 30; }, 'tab moved', before);
  await drag(`${ruler} .doc-ruler-tab`, 0, 60, async () => {
    assert.ok(await page.locator(`${ruler} .doc-ruler-tab.removing`).count() === 1, 'the mark fades when dragged off');
  });
  await settle(() => !document.querySelector('#documents .doc-ruler.h .doc-ruler-tab'), 'tab removed');
  // Undo: tab removed, tab moved, tab added, right, first line, left, then the typing; Redo brings back the left indent.
  await page.click(undo);
  await settle(() => document.querySelectorAll('#documents .doc-ruler.h .doc-ruler-tab').length === 1, 'undo removal');
  await page.click(undo);
  await page.click(undo);
  await settle(() => !document.querySelector('#documents .doc-ruler.h .doc-ruler-tab'), 'undo add');
  await page.click(undo);
  await settle(() => (parseFloat(getComputedStyle(document.querySelector('#documents .doc-page [data-para]')).marginInlineEnd) || 0) === 0, 'undo right');
  await page.click(undo);
  await settle((l) => Math.abs(parseFloat(getComputedStyle(document.querySelector('#documents .doc-page [data-para]')).textIndent) + l) < 1, 'undo first', left);
  assert.equal(await style(0, 'marginInlineStart'), left);
  await page.click(undo);
  await settle(() => (parseFloat(getComputedStyle(document.querySelector('#documents .doc-page [data-para]')).marginInlineStart) || 0) === 0, 'undo left');
  assert.equal(await style(1, 'marginInlineStart'), 0, 'each drag was one step');
  await page.click(redo);
  await settle((l) => parseFloat(getComputedStyle(document.querySelectorAll('#documents .doc-page [data-para]')[1]).marginInlineStart) === l, 'redo left', left);

  // The page follows the tab stops: in a new paragraph "Name<Tab>Value", a stop added on the ruler moves "Value" to it.
  await page.click('#documents .doc-page [data-para] >> nth=1');
  await page.keyboard.press('End');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Name');
  await page.keyboard.insertText('\t');
  await page.keyboard.type('Value');
  await page.waitForFunction(() => document.querySelectorAll('#documents .doc-page [data-para]')[2]?.textContent === 'Name\tValue');
  const marginX = await page.locator(`${ruler} .doc-ruler-marker.marginLeftMm`).boundingBox();
  const barBox = await page.locator(`${ruler} .doc-ruler-bar`).boundingBox();
  await page.mouse.click(marginX.x + marginX.width / 2 + 230, barBox.y + barBox.height / 2);
  await page.waitForSelector('#documents .doc-page [data-para][data-tabs] .doc-tab');
  const aligned = await page.evaluate(() => {
    const tab = document.querySelector('#documents .doc-page [data-para][data-tabs] .doc-tab').getBoundingClientRect();
    const mark = document.querySelector('#documents .doc-ruler.h .doc-ruler-tab').getBoundingClientRect();
    return { text: tab.right, stop: mark.left + 1 };
  });
  assert.ok(Math.abs(aligned.text - aligned.stop) < 2, `the text after the tab starts at the stop ${JSON.stringify(aligned)}`);
  // Typing after the tab keeps the stop; Undo removes the stop and the tab returns to the default width.
  await page.keyboard.type('!');
  await page.waitForFunction(() => document.querySelectorAll('#documents .doc-page [data-para]')[2]?.textContent === 'Name\tValue!');
  assert.equal(await page.locator('#documents .doc-page [data-para][data-tabs]').count(), 1);
  await page.click(undo);
  await page.click(undo);
  await settle(() => !document.querySelector('#documents .doc-page [data-para][data-tabs]'), 'undo the stop');
}

/** XLS42 inspector Number tab: decimal places, thousands separator and the format code, each one Undo step. */
export async function checkNumberTab(page, { app, ready }) {
  await page.goto(app + 'en/spreadsheets/');
  await ready(page);
  await page.click('#spreadsheets .home-new');
  await page.click('#spreadsheets td[data-ref="A1"]');
  await page.keyboard.type('1234.5');
  await page.keyboard.press('Enter');
  await page.click('#spreadsheets td[data-ref="A1"]');
  const cell = '#spreadsheets td[data-ref="A1"]';
  await page.click('#spreadsheets .inspector-tabs [role="tab"]:has-text("Number")');
  const tab = '#spreadsheets .workspace-inspector';
  await page.click(`${tab} .kit-stepper button[aria-label="Decimal places +"]`);
  await page.waitForFunction(() => document.querySelector('#spreadsheets .xls-format-code')?.value === '0.0');
  await page.click(`${tab} .kit-stepper button[aria-label="Decimal places +"]`);
  await page.waitForSelector(`${cell}:text-is("1234.50")`);
  assert.equal(await page.inputValue(`${tab} .xls-format-code`), '0.00');
  await page.click(`${tab} .xls-check:has-text("Thousands separator") input`);
  await page.waitForSelector(`${cell}:text-is("1,234.50")`);
  assert.equal(await page.inputValue(`${tab} .xls-format-code`), '#,##0.00');
  assert.equal(await page.inputValue(`${tab} .kit-stepper input`), '2');
  // The code typed by hand.
  await page.fill(`${tab} .xls-format-code`, '0.000');
  await page.press(`${tab} .xls-format-code`, 'Enter');
  await page.waitForSelector(`${cell}:text-is("1234.500")`);
  assert.ok(!(await page.isChecked(`${tab} .xls-check:has-text("Thousands separator") input`)));
  // One Undo step per change.
  const undo = '#spreadsheets .bar-tools button[aria-label^="Undo"]';
  await page.click(undo);
  await page.waitForSelector(`${cell}:text-is("1,234.50")`);
  await page.click(undo);
  await page.waitForSelector(`${cell}:text-is("1234.50")`);
}

/** DOC42 and XLS42 From Template…: the chooser (categories, cards with previews) builds the file and opens it with its content. */
export async function checkTemplates(page, { app, ready }) {
  await page.goto(app + 'en/documents/');
  await ready(page);
  await page.click('#documents .home-template');
  const window = 'dialog.templates-window[open]';
  await page.waitForSelector(`${window} .tpl-card[data-template="letter"]`);
  assert.deepEqual(await page.locator(`${window} .tpl-card`).evaluateAll((cards) => cards.map((c) => c.dataset.template)),
    ['letter', 'contract', 'resume', 'report', 'memo', 'minutes']);
  assert.deepEqual(await page.locator(`${window} .tpl-cat`).allTextContents(), ['All', 'Letters', 'Contracts', 'Reports', 'Personal']);
  // A category keeps only its templates.
  await page.click(`${window} .tpl-cat:text-is("Contracts")`);
  assert.deepEqual(await page.locator(`${window} .tpl-card:visible`).evaluateAll((cards) => cards.map((c) => c.dataset.template)), ['contract']);
  await page.click(`${window} .tpl-cat:text-is("All")`);
  // The preview is the template's real first page.
  await page.waitForSelector(`${window} .tpl-card[data-template="letter"] .tpl-doc`);
  await page.click(`${window} .tpl-card[data-template="letter"]`);
  await page.waitForSelector('#documents .doc-page [data-para]');
  assert.match(await page.textContent('#documents .doc-page'), /Your Company[\s\S]*Dear Ms Smith,/);
  assert.match(await page.title(), /^Letter — DOC42$/);

  await page.goto(app + 'en/spreadsheets/');
  await ready(page);
  await page.click('#spreadsheets .home-template');
  await page.waitForSelector(`${window} .tpl-card[data-template="budget"]`);
  assert.deepEqual(await page.locator(`${window} .tpl-card`).evaluateAll((cards) => cards.map((c) => c.dataset.template)),
    ['budget', 'invoice', 'expenses', 'vacations', 'timesheet', 'todo']);
  await page.click(`${window} .tpl-card[data-template="budget"]`);
  // The formulas are live: balance = actual income 3150 − actual expenses 2580.
  await page.waitForSelector('#spreadsheets td[data-ref="A16"]:text-is("Balance")');
  assert.match(await page.textContent('#spreadsheets td[data-ref="C16"]'), /^570([.,]00)?$/);
  assert.match(await page.textContent('#spreadsheets td[data-ref="C6"]'), /^3,?150([.,]00)?$/);
}

/**
 * The status bar zoom in every editor (−, slider, +, a click on the percentage fits) and DOC42's page count and
 * proofing language.
 */
export async function checkStatusBar(page, { app, ready }) {
  await page.goto(app + 'en/documents/');
  await ready(page);
  await page.click('#documents .home-new');
  const zoom = '#documents .shell-status .status-zoom';
  await page.waitForSelector(`${zoom} .zoom-slider`);
  const label = () => page.textContent(`${zoom} .zoom-label`);
  assert.equal(await label(), '100%');
  await page.click(`${zoom} .zoom-in`);
  assert.equal(await label(), '125%');
  assert.equal(await page.evaluate(() => document.querySelector('#documents .page-wrap').style.zoom), '1.25');
  await page.click(`${zoom} .zoom-out`);
  await page.click(`${zoom} .zoom-out`);
  assert.equal(await label(), '90%');
  await page.locator(`${zoom} .zoom-slider`).fill('0');
  assert.equal(await label(), '50%');
  assert.ok(await page.locator(`${zoom} .zoom-out`).isDisabled(), 'no zoom below the smallest level');
  // The percentage fits the page width into the window.
  await page.click(`${zoom} .zoom-fit`);
  const fitted = await page.evaluate(() => {
    const canvas = document.querySelector('#documents .doc-canvas').getBoundingClientRect();
    const paper = document.querySelector('#documents .doc-page').getBoundingClientRect();
    return { canvas: canvas.width, paper: paper.width };
  });
  assert.ok(fitted.paper <= fitted.canvas && fitted.paper > fitted.canvas - 90, `the page fills the width ${JSON.stringify(fitted)}`);
  // Page n of m (Pages view only), then the words, then the proofing language.
  const pageStatus = '#documents .shell-status .doc-page-status';
  assert.equal(await page.textContent(pageStatus), 'Page 1 of 1');
  await page.click('#documents .doc-page');
  for (let i = 0; i < 70; i++) await page.keyboard.press('Enter');
  await page.waitForFunction((sel) => /^Page \d of [2-9]$/.test(document.querySelector(sel).textContent), pageStatus)
    .catch(async (e) => { throw new Error(`${e.message}: ${await page.textContent(pageStatus)}`); });
  await page.click('#documents .doc-view-switch button[aria-label^="Continuous"], #documents .shell-status button[title^="Continuous"]');
  assert.ok(await page.locator(pageStatus).isHidden(), 'no page count in the Continuous view');
  await page.click('#documents .doc-view-switch button[aria-label^="Pages"], #documents .shell-status button[title^="Pages"]');
  assert.ok(await page.locator(pageStatus).isVisible());
  const proofing = '#documents .shell-status .doc-proofing';
  assert.equal(await page.textContent(proofing), 'Automatic');
  await page.click(proofing);
  await page.click('.menu [role^="menuitem"]:has-text("Deutsch")');
  assert.equal(await page.textContent(proofing), 'Deutsch');
  assert.equal(await page.getAttribute('#documents .doc-page', 'lang'), 'de', 'spelling is checked in German');
  await page.click(proofing);
  await page.click('.menu [role^="menuitem"]:has-text("Automatic")');
  assert.equal(await page.getAttribute('#documents .doc-page', 'lang'), null);

  // PPT42: the percentage fits the slide; the slider and buttons step through the levels.
  await page.goto(app + 'en/presentations/');
  await ready(page);
  await page.click('#presentations .home-new');
  const slideZoom = '#presentations .shell-status .status-zoom';
  await page.waitForSelector(`${slideZoom} .zoom-slider`);
  assert.equal(await page.textContent(`${slideZoom} .zoom-label`), 'Fit');
  await page.click(`${slideZoom} .zoom-in`);
  assert.equal(await page.textContent(`${slideZoom} .zoom-label`), '150%');
  await page.click(`${slideZoom} .zoom-fit`);
  assert.equal(await page.textContent(`${slideZoom} .zoom-label`), 'Fit');
}

/** PPT42 Slide ▾ (layout thumbnails) and the accent ▶ Play ▾ (current slide; from the beginning, presenter view). */
export async function checkSlideToolbar(page, { app, ready }) {
  await page.goto(app + 'en/presentations/');
  await ready(page);
  await page.click('#presentations .home-new');
  const slideButton = '#presentations .editor-bar .new-slide-button';
  await page.waitForSelector(slideButton);
  // Slide ▾ comes before Insert ▾ in the toolbar row; Play is at the right, before search.
  assert.deepEqual(await page.locator('#presentations .editor-bar .bar-tools > *').evaluateAll((items) =>
    items.map((b) => b.classList.contains('new-slide-button') ? 'slide' : b.classList.contains('insert-button') ? 'insert' : b.getAttribute('aria-label') ?? b.className)
      .filter((x) => x === 'slide' || x === 'insert')), ['slide', 'insert']);
  assert.ok(await page.locator('#presentations .editor-actions > .play-split + .find-command').count() === 1, 'Play precedes search');
  assert.equal(await page.locator('#presentations .toolbar .new-slide-button, #presentations .toolbar [data-tool="slides"]').count(), 0);
  const count = () => page.locator('#presentations .slide-strip .rail-item, #presentations .slide-strip [role="option"]').count();
  const before = await count();
  await page.click(slideButton);
  const popover = 'dialog.slide-layout-popover[open]';
  await page.waitForSelector(popover);
  assert.equal(await page.getAttribute(slideButton, 'aria-expanded'), 'true');
  assert.deepEqual(await page.locator(`${popover} .slide-layout-choice`).evaluateAll((b) => b.map((x) => x.dataset.layout)),
    ['title', 'title-content', 'section', 'two-content', 'title-only', 'blank']);
  assert.equal(await page.locator(`${popover} .slide-layout-art`).count(), 6, 'each layout is drawn as a thumbnail');
  await page.click(`${popover} .slide-layout-choice[data-layout="two-content"]`);
  await page.waitForSelector(popover, { state: 'detached' }).catch(() => {});
  assert.ok(await page.locator('dialog.slide-layout-popover').evaluate((d) => !d.open));
  await page.waitForFunction((n) => document.querySelectorAll('#presentations .slide-strip .rail-item, #presentations .slide-strip [role="option"]').length === n + 1, before);
  await page.waitForFunction(() => /Slide 2 of 2/.test(document.querySelector('#presentations .toolbar').textContent), null, { timeout: 10_000 });
  // ▶ Play starts from the current slide (2); the menu offers the beginning and the presenter view.
  await page.click('#presentations .play-split .play-main');
  await page.waitForSelector('.slideshow');
  await page.keyboard.press('Escape');
  await page.waitForSelector('.slideshow', { state: 'detached' });
  await page.click('#presentations .play-split .play-more');
  assert.deepEqual(await page.locator('.menu [role^="menuitem"]').allTextContents(),
    ['Play slideshow', 'Play from the first slide', 'Presenter view', 'Rehearse with Presenter View', 'Present in Window']);
  // Present in Window: the show fills the browser window without full screen.
  await page.click('.menu [role^="menuitem"]:has-text("Present in Window")');
  await page.waitForSelector('.slideshow.in-window:not(.presenter)');
  assert.equal(await page.evaluate(() => document.fullscreenElement), null);
  assert.equal(await page.getAttribute('.slideshow', 'aria-label'), 'Present in Window');
  await page.keyboard.press('Escape');
  await page.waitForSelector('.slideshow', { state: 'detached' });
  // Rehearse: the presenter view in the window, with the time on the current slide that restarts on the next slide.
  await page.click('#presentations .play-split .play-more');
  await page.click('.menu [role^="menuitem"]:has-text("Rehearse with Presenter View")');
  await page.waitForSelector('.slideshow.presenter.rehearse.in-window .show-slide-clock:not([hidden])');
  assert.equal(await page.evaluate(() => document.fullscreenElement), null);
  await page.waitForFunction(() => /^00:0[1-9]$/.test(document.querySelector('.show-slide-clock').textContent), null, { timeout: 5000 });
  await page.keyboard.press('Home');
  await page.waitForTimeout(600);
  assert.equal(await page.textContent('.show-slide-clock'), '00:00', 'the slide time restarts on another slide');
  assert.match(await page.textContent('.show-clock'), /^00:0[1-9]$/, 'the total keeps running');
  await page.keyboard.press('Escape');
  await page.waitForSelector('.slideshow', { state: 'detached' });
}

/** SCN42: PDF pages show the page itself (rendered), not a placeholder. */
export async function checkScanThumbnails(page, { app, ready }) {
  await page.goto(app + 'en/scans/');
  await ready(page);
  await page.locator('#scans input[multiple]').setInputFiles(join(fixtures, 'multi-page.pdf'));
  await page.waitForFunction(() => document.querySelectorAll('#scans .scan-card').length === 5, null, { timeout: 30_000 });
  await page.waitForFunction(() => [...document.querySelectorAll('#scans .scan-card .scan-art img')].every((i) => i.complete && i.naturalWidth > 0)
    && document.querySelectorAll('#scans .scan-card .scan-art img').length === 5, null, { timeout: 30_000 });
  // The rendered first page is mostly white paper with dark text.
  const ink = await page.$eval('#scans .scan-card .scan-art img', (img) => {
    const c = document.createElement('canvas');
    c.width = img.naturalWidth; c.height = img.naturalHeight;
    const g = c.getContext('2d');
    g.drawImage(img, 0, 0);
    const d = g.getImageData(0, 0, c.width, c.height).data;
    let dark = 0, light = 0;
    for (let i = 0; i < d.length; i += 4) { const v = (d[i] + d[i + 1] + d[i + 2]) / 3; if (v < 100) dark++; else if (v > 230) light++; }
    return { dark: dark / (d.length / 4), light: light / (d.length / 4), ratio: c.width / c.height };
  });
  assert.ok(ink.light > 0.7 && ink.dark > 0.002, `a page with text ${JSON.stringify(ink)}`);
  assert.ok(ink.ratio < 1, 'portrait page');
}

// Standalone: node test/frame-ui.mjs [--dir dist]
if (import.meta.url === `file://${process.argv[1]}`) {
  const { resolve } = await import('node:path');
  const { serveApp } = await import('./serve.mjs');
  const { chromium } = await import('playwright');
  const root = join(dirname(fileURLToPath(import.meta.url)), '..');
  const dir = resolve(process.argv.includes('--dir') ? process.argv[process.argv.indexOf('--dir') + 1] : join(root, 'dist'));
  const server = await serveApp(dir, join(root, 'test/fixtures/hosting-headers'));
  const browser = await chromium.launch({ headless: true });
  const ready = (page) => page.waitForFunction(() => document.body.dataset.ready === 'true', null, { timeout: 90_000 });
  let failed = false;
  for (const [name, check] of [['save in place through the File System Access API', checkSaveInPlace], ['DOC42 ruler margin drag with Undo/Redo', checkRulerDrag],
    ['DOC42 ruler indents and tab stops with Undo/Redo', checkRulerIndents], ['XLS42 Number tab', checkNumberTab],
    ['DOC42/XLS42 From Template…', checkTemplates], ['status bar zoom, DOC42 page count and proofing language', checkStatusBar],
    ['PPT42 Slide ▾ and ▶ Play ▾', checkSlideToolbar], ['SCN42 PDF page thumbnails', checkScanThumbnails]]) {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, acceptDownloads: true });
    const page = await context.newPage();
    try { await check(page, { app: `${server.origin}/app/`, ready }); console.log(`ok   ${name}`); }
    catch (error) { failed = true; console.log(`FAIL ${name}\n${error.stack}`); }
    finally { await context.close(); }
  }
  await browser.close();
  await server.close();
  process.exit(failed ? 1 : 0);
}
